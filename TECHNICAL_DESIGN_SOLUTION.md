# Autonomous Agent Operations Platform

## Technical Design Solution (TDS)

| Field | Value |
|---|---|
| Document status | **Implementation baseline – v1.2** |
| Version | 1.2.0 |
| Date | 2026-12-21 |
| Product | Autonomous Agent Operations Platform (AAOP) |
| Initial target user | Individual software developers running multiple AI coding agents |
| Initial deployment | Local-first desktop application |
| Primary implementation target | macOS first; keep Windows/Linux boundaries explicit |
| Intended implementation agent | Claude Code |

> **Implementation instruction:** Treat this document as the source of truth for the v1 implementation. Implement incrementally in the milestones near the end. Do not silently expand scope, invent unsupported provider capabilities, or replace the architecture with a more complicated framework. When a provider capability is uncertain, probe the installed version and report the limitation instead of pretending the capability exists.

### Changelog

**1.2.0 (2026-12-21)**

- UI design recorded (§13.0): design system and app screens, provisionally approved; to be reviewed again against the implementation.
- Navigation gains **Approvals** (§13.1), so pending permission requests have their own inbox.
- UI stack fixed: Tailwind CSS + shadcn/ui (Radix) themed from the design system tokens (ADR-017).
- User-facing behaviour after the MVP is recorded in `docs/guideline-notes.md`, the source for the user guide. Keep it current with every product change.
- Agent sessions screens:
  - Sessions without a task get short titles: "Planning: …", "Plan discussion: …", "Review: …" (`LaunchOptions.title`; migration 0010 renames older ones).
  - The list filters by project, pages to fit the window, and its subtitles show the project, the task when it differs and the turn.
  - The session screen pages its timeline newest first (50 per page).
  - The header shows the full title with Stop beside it, the status as a prominent badge, and the status reason in plain words.
- Plan steps without checks (ADR-022): a step that finishes unverified is reviewed too, then waits for the user to accept it. The orchestrator finishes turns with the note "finished by AAOP for the plan".
- Generated files (ADR-023, §11.4): fingerprints and plan snapshots leave out caches and OS/editor litter (`infrastructure/generated.rs`); projects AAOP creates start with a `.gitignore`.
- Milestone 9.2 (ADR-022): migration 0009 adds:
  - `tasks.kind` (`work` | `integration`, the hidden plan-branch checks task);
  - `plans.review_enabled`, `plans.integration_task_id`;
  - `plan_milestones.check_status` / `check_note`;
  - `plan_steps.review_session_id`.

  Commands `plan_fix_step` and `plan_recheck_milestone`. A step whose checks passed is reviewed (`reviewing`) before the merge gate. Failed checks, requested changes and conflicts are retried automatically up to `max_auto_retries`.
- Plan handoffs (ADR-022, §10.3 applied to plans): a merged step's handoff note is committed as `docs/plan/handoffs/<key>.md` on the plan branch. A step's prompt carries the full notes of its direct dependencies and summaries of indirect ones, within about 6,000 characters, with a pointer to the files for the rest.
- Plan discussion (ADR-022): migration 0008 adds `plan_messages` (`role` user/agent, `text`, `note` describing what a reply changed, `session_id`).
- Plan documents (ADR-022): migration 0007 adds `plans.documents_json` (paths under `docs/plan/` on the plan branch). The plan branch and worktree are created with the plan, and the planning agent runs in that worktree.
- Milestone 9.1, plans (ADR-022): migration 0006 adds `plans`, `plan_milestones`, `plan_steps`, `plan_step_deps` and `tasks.start_from_ref`.
  - **Orchestrator:** `PlanService::reconcile` runs in the 5 s background loop and after every plan action.
  - **Outlines:** the planning agent's `aaop_plan` block is parsed at ingest, before the result text is shortened (`aaop_blocks` in the payload).
  - **Snapshot commits:** they use the repository's Git identity, or "AAOP" when none is configured.
  - **Step permissions:** step tasks use `acceptEdits`, with the bridge for everything else.
- Conversation tasks (ADR-021, after Milestone 8):
  - A primary turn that completes or is stopped moves the task to `waiting_for_input`; a failed turn still goes `failed`. The earlier rule "completed primary session → `verifying` or `completed_unverified`" is replaced: verification runs when the user **finishes** the task.
  - `task_follow_up(taskId, message)`: resumes the conversation (`--resume … --fork-session`) when the provider supports it; otherwise it starts a new conversation from the contract, the checkpoint and the request. It does not count against `budget_max_attempts` (`is_launch` excludes `waiting_for_input → queued`).
  - `task_finish(taskId)`: `waiting_for_input → verifying` when the project has presets, otherwise `→ completed_unverified`.
- Milestone 8 implementation notes (§7.6–§7.8):
  - **Providers:**
    - Codex CLI 0.179.0 runs through `codex exec --json` (ADR-020);
    - Gemini CLI 0.74.1 runs through `-p … --output-format stream-json --session-id <uuid> --skip-trust --approval-mode …`;
    - both are detached like Claude Code and use the same supervisor, verification, recovery and checkpoints.
  - **Not verified with a live run.** No Codex or Gemini account was available. The adapters follow the official docs and source schemas, plus real probe and "not logged in" output from the installed CLIs, and the UI labels them experimental. See `docs/provider-notes/codex.md` and `gemini-cli.md`.
  - **Provider boundary:**
    - each adapter now supplies its display name, install locations, whether it pre-assigns the session id (Claude, Gemini) or reads it from the first event (Codex), and whether it has been verified live;
    - detection probes every provider outside the database lock;
    - Node-based CLIs get their own folder first on PATH.
  - **Permission mapping:**
    - Codex sandbox: `workspace-write`, or `read-only` for `plan`;
    - Gemini approval mode: `default`, `auto_edit` for `acceptEdits`, `plan`;
    - bypass and yolo modes are refused;
    - approvals and observer hooks remain Claude Code only.
  - Resume is unsupported for both new providers until verified (ADR-012).
  - Migration 0005 adds `tasks.provider` (default `claude_code`); a task only runs on an installation of its provider.
  - The agent's `aaop_checkpoint` block is also read from the last assistant message (Codex).
- Milestone 7 implementation notes (§5.12, §6.1, §12):
  - **Checkpoints:** a new version is written when a primary session ends and again when verification finishes. It holds:
    - app facts: last session outcome, changed files, verdict;
    - the agent's `aaop_checkpoint` block, parsed from the final result before it is shortened and shown as unverified;
    - every user entry.
    User edits are saved as new versions with optimistic concurrency (`conflict` error on a stale version). An entry keeps the `app` or `agent` source only while unchanged.
  - Every task prompt asks for the `aaop_checkpoint` block. A fresh relaunch adds "Where the previous attempt left off" from the checkpoint; the previous transcript is never sent.
  - **Resume:** `-p --resume <previous> --fork-session --session-id <new>`, verified on CLI 2.1.354 (the fork keeps the conversation under the new id). Capability `resume_session` needs both flags and version 2.1.354 or later.
    - It is offered only when the previous primary session has ended and its worktree still exists.
    - The new session records `resumed_from_session_id`.
    - It counts as a launch attempt.
  - **Recovery** re-attaches only when the PID, the recorded start time and the process group all match; otherwise the remaining log decides, and without a final result the session is `unknown`. `recovery.reconciled` records the evidence (pid, start time, recorded and current process group, offsets).
  - **New user edge `running → failed`:** allowed only when the primary session is `unknown` or has ended, with a required note ("closed after checking").
  - **Stall suggestions:** `task.stall_suggested` with reason `silence` (no provider event for `stall_after_seconds`, default 600) or `repeat` (the same tool call with identical input three times in a row). Suggestions are never applied; the user marks the task stalled or dismisses. A suggestion is withdrawn when activity resumes or the task leaves `running`.
  - Migration 0004 adds `agent_sessions.resumed_from_session_id` and the task stall columns.
  - New commands: `checkpoint_list`, `checkpoint_save`, `task_dismiss_stall`, `task_mark_stalled`, `task_mark_failed_after_check`, `task_set_stall_after` (60–86400 s, set in minutes on the task's Overview tab). `session_launch` takes `resume`.
- Milestone 6 implementation notes (§7.5 external observation):
  - Hooks go in `.claude/settings.local.json`, the project-local file. When it is not ignored by Git, the install adds it to `.git/info/exclude`, which is local and never committed. Install, repair and uninstall each show the exact before/after text first, and are refused if the file changed since that preview.
  - Events installed:
    - with matcher `*`: `SessionStart`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `Notification`, `SubagentStop`;
    - without matcher: `UserPromptSubmit`, `Stop`, `SessionEnd`.
  - Verified on CLI 2.1.354: hooks fire in `claude -p` without a trust prompt. A slow or missing helper does not slow Claude Code down.
  - Task worktrees contain only tracked files, so project-local hooks do not fire inside managed sessions in Git projects. In non-Git projects they do: those events join the managed session by `provider_session_id` with `source = hook` and never change its state.
  - Limits: 64 KB per observation message, 20 events/s per session (burst 200). Dropped events are counted. A `running` observed session with no events for 10 minutes goes `unknown`; `idle` never does.
  - New observed edges (§6.2): `discovering → idle | completed` and `unknown → idle`, for hooks installed in the middle of a session.
  - New commands: `observation_status`, `observation_preview`, `observation_apply`, `observation_diagnostics`.
- Milestone 5 implementation notes (§11):
  - Every preset of a project applies to every task of that project. Only `required` presets decide success; the others are informational.
  - The fingerprint is SHA-256 over `HEAD`, `git diff --binary HEAD` and each untracked, non-ignored file (files over 5 MB are hashed by size and mtime and flagged `partial`). Non-Git projects use a bounded folder walk.
  - When a primary session completes, the task goes `verifying` if the project has presets. The verdict:
    - all required presets passed on one fingerprint that is still current → `succeeded`;
    - a required preset failed or timed out → `failed`;
    - an environment failure (executable missing or not startable, folder outside the artifact) → `blocked`;
    - mutated, cancelled or missing evidence → `completed_unverified`.
  - Runs left in progress by an app restart are recorded as cancelled, and their task goes back to `completed_unverified`.
  - Debug builds honour `AAOP_DATA_DIR` (a separate data folder for tests and demos); release builds always use the platform app-data folder.
  - Stale applies only to runs that produced evidence (passed, failed, timed out). Mutated, cancelled and environment-failure runs keep their own status.
  - New commands: preset CRUD, `task_run_verification`, `task_cancel_verification`, `task_get_verification` (includes staleness), `task_accept_manual` and `verification_get_log`. New event topic: `aaop://verification-updated`.
- Milestone 4 implementation notes (§7.5.1):
  - The permission helper is the app binary in helper mode (ADR-018).
  - The bridge is used when the CLI lists `--permission-prompts` and `--mcp-config` and its version is at least 2.1.353. The default mode is then `manual`. Older versions fall back to static permissions.
  - The approval timeout is set per task (`approvalTimeoutSeconds`, 30–3600 s, default 600). `MCP_TOOL_TIMEOUT` is set to the timeout plus 60 s. A wait of 660 s was verified on 2.1.353.
  - Migration `0003` adds `approvals.scope` (`once` or `session`) and `approvals.tool_name`.
  - When a request times out, the approval is marked expired at once, and a sweeper runs every 5 s for leftovers.
  - When a session ends with requests still pending, they are cancelled and the session leaves `waiting_for_approval` before it is finalized.
  - Denials that happened while AAOP was closed are recorded as `app_unavailable` from the log, by the watcher or by startup reconciliation.
  - New commands: `approval_list` and `approval_decide`. New event topic: `aaop://approval-updated`. An OS notification shows the tool name only.
- Milestone 3 implementation notes:
  - Migration `0002` adds `agent_sessions.title`, `tasks.worktree_setup_log_path` and `tasks.worktree_removed_at`.
  - Worktrees live in `app-data/worktrees/<project-id6>/<slug>-<task-id6>`, on branch `aaop/<slug>-<task-id6>`. The setup log is kept in `app-data/setup-logs/<task-id>.log`, outside the worktree, so it never shows up in the diff. The log records names and byte sizes of copied files, never their contents.
  - The setup preset runs on the first launch, and again when relaunching a `blocked` task.
  - Sessions without a task, and every session in a non-Git project, run in the project root. Only one of these may be active per project; a second one is refused with error code `project_busy`.
  - New commands: `dashboard_get_summary`, `events_list`, `session_get_logs`, `task_get_events`, `task_get_diff`, `task_remove_worktree`, `project_get_worktree_setup` and `project_set_worktree_setup`. New event topic: `aaop://task-updated`.
  - The designed UI replaces the M2 console (§13.0). It is built with Tailwind v4 and the design system's tokens and component CSS, Radix dialog/tabs, cmdk (⌘K), TanStack Query (refreshed by the `aaop://` events) and a virtualised log viewer. Log lines have a fixed height and scroll sideways. Fonts are bundled. Sections of later milestones (Approvals, Verification, Checkpoints, hooks) stay hidden until they work. The native folder picker uses `tauri-plugin-dialog` (`dialog:allow-open`). `task_get_setup_log` returns the setup log.
  - In M3 the diff is computed on demand. Storing it as an artifact with a fingerprint comes with verification (M5).
- Milestone 2 implementation notes (§8.2): the tailer polls every 200 ms. Its dedupe key is `<session>:id:<provider uuid>:<block>`, or `<session>:stdout:<byte offset>:<block>` when the line has no provider id. A managed session becomes `completed`/`failed` only after the process is gone. Without a final `result` it becomes `unknown`, or `failed` when a non-zero exit code is known. After an app restart the exit code is unknown (null). The test fake provider is built only with the `fake-provider` Cargo feature and is never bundled.
- Milestone 1 schema notes (§9.2): `projects.is_git`, `tasks.status_reason`, `tasks.attempts_used`, `user_settings`, CHECK constraints on enum columns, a unique partial index for one primary session per task, and triggers that make `agent_events`/`task_events` append-only.

**1.1.0 (2026-12-21)**

- Per-task Git worktree isolation moved into MVP (ADR-013).
- Provider tool permissions in headless mode are answered through the AAOP UI via a permission bridge (ADR-014). Fail-closed.
- Managed sessions are detached from the app process: stdout/stderr go directly to files that AAOP tails; sessions survive app quit/crash (ADR-015).
- Local IPC for helpers uses a `0600` Unix domain socket instead of TCP + bearer token (ADR-016).
- Persistence and time libraries fixed: rusqlite + chrono.
- Task state machine: explicit `running → verifying` trigger, stall policy, `accepted_manual`, retry from `budget_exhausted`.
- Checkpoint sources defined (app-derived, agent-reported, user-confirmed).
- Artifact fingerprint includes untracked files; fingerprint captured before and after verification.
- Milestones re-ordered; hook observation moved before recovery.
- Worktree setup preset per project (copy files + setup commands; failure ⇒ `blocked`); AAOP never auto-commits, the task artifact is the working-tree diff against `base_ref`; hook events from managed sessions merge into the managed session; cost budget checked only between runs.
- Milestone 0 spike results applied: prompt-tool contract verified, approval `request_id` = provider `tool_use_id`, `MCP_TOOL_TIMEOUT` on launch, worktree branch cleanup is separate.
- Diagrams reviewed against the text and rendered (`docs/diagrams/`): write order fixed in the component diagram, missing failure edges added to the task state machine, new managed/observed session state diagrams, failure branches and `request_id` idempotency in the permission bridge, `project_verification_commands` table added, `approvals.task_id` made nullable for unassigned sessions.

**1.0.0** — initial baseline.

---

## 0. Executive Summary

### 0.1 Product definition

Autonomous Agent Operations Platform is a local-first command center for developers to **monitor, control, coordinate, recover and verify AI coding agents**.

It is an operations and reliability layer around existing coding-agent products. It is **not** a replacement coding model and is **not** initially a new autonomous coding-agent framework.

The platform should let a developer answer, at any time:

1. Which coding-agent sessions are running, waiting, blocked, failed or completed?
2. What task is each session working on, and what outcome is expected?
3. What has happened so far: prompts, tool activity, status transitions, errors and outputs, to the extent the provider exposes them?
4. Which sessions need attention or approval?
5. What did the agent change, and what evidence proves that the task is complete?
6. Can the work safely resume after an interruption without repeating an external side effect?

### 0.2 Product positioning

**One command center to monitor, control, coordinate and verify your AI coding agents.**

A useful distinction:

- A basic monitor tells the developer that an agent is running.
- An orchestration tool assigns work to agents.
- AAOP should help the developer understand whether the work is progressing correctly, retain its state, recover from interruptions and establish whether the result is acceptable.

### 0.3 Architecture direction

Build a desktop-first, single-user, local-first application:

- **Desktop shell:** Tauri 2.
- **Frontend:** React + TypeScript + Vite.
- **Local runtime:** Rust, hosted by the Tauri application in v1.
- **Persistence:** SQLite, stored in the OS application-data directory.
- **Provider integration:** Adapter pattern; first provider is Claude Code.
- **UI/backend communication:** Tauri commands for request/response and Tauri events for live updates.
- **Execution:** Launch provider CLIs as detached processes using explicit executable paths and argument arrays; never build shell command strings from user input. Provider output is written directly to per-session files that AAOP tails, so sessions survive app quit/crash.
- **Isolation:** Each task that launches code-changing work runs in its own Git worktree and branch.
- **Permissions:** Provider tool-permission prompts in headless mode are routed to the AAOP UI through an AAOP-owned permission bridge (MCP stdio helper + local Unix socket).
- **External session observation:** Opt-in provider hooks/instrumentation, added after managed-session execution works. A provider's capabilities must be represented honestly.

No cloud service, user account, team backend, hosted database, or microservice fleet is required for v1.

### 0.4 Core design rule

**Task and Agent Session are separate first-class entities.**

- A `Task` represents the intended work, its contract, constraints, acceptance criteria, state and delivery outcome.
- An `AgentSession` represents one concrete execution session inside a provider such as Claude Code or Codex.
- One task can use multiple sessions, including sessions from different providers, retries or follow-up sessions.
- A session can be launched without a task and remain an unassigned session.
- A task can exist before any session has been started.

Do not build a data model where a task is merely a label on a terminal process or where every provider session is forced into a task.

---

## 1. Product Scope

### 1.1 Primary user

An individual developer who uses one or more AI coding agents (for example Claude Code, Codex CLI and Gemini CLI) across one or more local repositories and wants a unified place to operate them.

### 1.2 Jobs to be done

- See all managed agent sessions in one dashboard.
- Launch an agent against a selected project/repository.
- Associate a session with a task contract.
- Follow live lifecycle and activity events.
- Inspect logs and provider events without losing their original source information.
- Stop or interrupt a session that the application owns, where the OS/provider allows it.
- Resume a provider session when the provider exposes a supported resume mechanism.
- See when a provider is waiting for human input or approval, when that information is observable.
- Run verification commands and attach evidence to a task.
- Recover task/session state after app restart.

### 1.3 MVP scope (v1)

The first implementation must deliver one complete, reliable vertical slice:

1. Add a local project/repository.
2. Detect or configure a Claude Code executable.
3. Create a task with a minimal contract.
4. Start a managed Claude Code session from the application.
5. Stream and persist structured output/events.
6. Display session state and activity in real time.
7. Stop/interupt a process owned by the application.
8. Persist task state, session metadata and event history.
9. Recover the application view after restart and accurately mark sessions whose process outcome cannot be confirmed.
10. Run one or more user-configured verification commands against the project's working directory and retain exit code/output/evidence.
11. Show an honest final task outcome: succeeded, failed, blocked, budget-exhausted, stalled, cancelled or incomplete.
12. Run each launched task in its own Git worktree/branch so parallel tasks in one repository do not overwrite each other.
13. Route provider tool-permission requests to the AAOP UI, let the user approve/deny, and return the decision to the running session.
14. Keep managed sessions running when the AAOP app is quit or crashes, and resume event ingestion from the saved log offset on restart.

**Important:** The first vertical slice is not considered complete if it only shows a fake dashboard with mocked sessions. At least one real Claude Code process must be launched and its structured output persisted end to end.

### 1.4 Explicitly deferred

Do not implement these as part of the first vertical slice unless the codebase already has them and they do not delay core reliability:

- Fully autonomous multi-agent task decomposition.
- Agent-to-agent messaging or a simulated “AI team”.
- Complex workflow graph editor.
- Automatic model selection or automatic provider switching.
- Automatic merge of task worktree branches, release or deployment.
- Cloud sync, accounts, billing or multi-tenant infrastructure.
- Team/enterprise roles and permissions.

After the MVP, ADR-022 (Milestone 9) relaxes the first and third items partly: an agent *proposes* how a design document splits into steps and the user approves it, and dependencies are edited as a list. Fully autonomous decomposition stays deferred. ADR-024 later added automatic merging into the plan branch (opt-in), and ADR-032 a read-only graph view of a plan; a general workflow graph editor remains a non-goal.
- Remote machine orchestration.
- Automatic long-term memory extraction across unrelated projects.
- Automatic learning that changes prompts, policies or permissions without review.
- Token/cost figures presented as exact when the provider does not expose reliable usage data.

The architecture must leave extension points for these capabilities, but the MVP must remain a small complete system.

### 1.5 Managed vs observed sessions

The platform must distinguish two session origins:

- **Managed session:** AAOP started the provider process and recorded its process-group identity. This is the primary v1 path. The process is detached from the AAOP app process (ADR-015), so ownership is established by the recorded PID/process group + start time, not by an in-memory child handle. Process control can be offered subject to OS/provider behavior.
- **Observed session:** The developer started the provider outside AAOP and AAOP receives telemetry through an installed hook/integration. This is best-effort observation. AAOP does not own the process and must not claim it can stop, resume or control it unless the provider offers a documented control interface.

Represent session origin and capabilities in the database and UI. Do not infer ownership merely from a provider session ID.

---

## 2. Foundational Architecture Principles

The design incorporates the principles from the user-provided article **“Harness, Memory, Loops & Graphs: The Architecture of Reliable AI Agents”**. These are system responsibilities, not a mandate to create one microservice per item.

### 2.1 Contract-first task definition

A task contract defines:

- Objective: the intended outcome.
- Constraints: what must not change or what actions are not allowed.
- Acceptance criteria: evidence required before declaring success.
- Delivery: expected artifact(s), such as a patch, commit, test report or pull request.

Separate immutable requirements from changeable hypotheses/plans. The agent can revise its approach; it cannot silently rewrite the acceptance criteria.

### 2.2 Observable execution harness

The runtime is responsible for:

- Creating and supervising provider processes.
- Delivering configured task context.
- Capturing stdout, stderr, exit codes and provider events.
- Enforcing local execution boundaries and permissions where possible.
- Recording lifecycle and tool activity.
- Distinguishing provider/model failures from local environment failures.

A generic “command failed” message is not enough. Persist structured information about the failure source and execution step.

### 2.3 Separate context, memory, state and history

These concepts must not be stored as one undifferentiated transcript:

| Concept | Meaning | v1 storage |
|---|---|---|
| Context | Information provided to the model for its current decision | Task contract, selected project files/instructions and prompt payload references |
| Memory | Reusable knowledge across tasks | Minimal project notes only; no automatic global memory synthesis in MVP |
| Task state | Current phase and confirmed/unresolved facts for one task | `tasks` row + task state snapshot |
| Event history | What happened during execution | Append-only `agent_events` and `task_events` |

Logs/transcripts may be large. Store them separately from compact task summaries and keep references between them.

### 2.4 Evidence-based loops

A correction loop is:

`Produce -> Check -> Interpret failure -> Correct -> Check again`

Every automated retry policy must define:

- Target outcome.
- Permitted actions.
- Evidence used to evaluate progress.
- Feedback delivered after failure.
- Maximum attempts, time and estimated spend (where available).
- Stop conditions.

Stop outcomes must remain distinct:

- `success`: acceptance criteria satisfied.
- `budget_exhausted`: explicit time/attempt/cost limit reached.
- `stalled`: attempts are no longer producing useful progress.
- `failed`: a non-recoverable failure occurred.
- `blocked`: a human decision, missing dependency or permission is required.
- `cancelled`: user cancelled the task.

Do not implement infinite retry loops. In MVP, retries are explicit/manual unless a bounded retry policy has been configured.

### 2.5 Explicit dependencies and handoffs

The v1 schema should support task-session links and future dependency edges, but a visual DAG editor is deferred. A future handoff must transfer a compact work package containing objective, artifact references, acceptance criteria, confirmed facts, rejected hypotheses, known limitations and requested output—not an unfiltered conversation dump.

### 2.6 Targeted recovery

When one output fails verification, do not automatically discard unrelated successful outputs. Persist artifacts and verification at an appropriate unit level. Invalidate downstream evidence only when an upstream artifact or assumption it depends on changes.

### 2.7 Recovery means reconciliation

A checkpoint records what the system believed. Recovery must determine what is true now.

For side-effecting operations, track:

`planned -> submitted -> confirmed`

or:

`planned -> submitted -> outcome_unknown`

An unknown result must be reconciled against the external system before retrying. Never blindly repeat a create/publish/merge operation if the first request may have succeeded.

### 2.8 Independent verification

Task completion is based on evidence tied to a specific artifact version, not on the provider's final message alone. Verification types include:

- Structural: required files/schema/allowed diff.
- Behavioral: tests or executable checks.
- Integration: interactions between components.
- Source/evidence: claim is supported by source evidence.
- Judgment-based: explicit review rubric.

For consequential operations, keep critical acceptance checks outside the executor's unrestricted control.

### 2.9 Human decisions at meaningful boundaries

Approval requests must show:

- Exact proposed action.
- Exact artifact/version being approved.
- Evidence.
- Remaining uncertainty.
- Expected consequences and recovery options.

MVP approval is limited to actions the application itself is about to perform. Provider-native permission prompts remain provider-owned unless a documented API integration is implemented.

### 2.10 Smallest complete system first

Start with one task contract, one provider, one managed session, durable state, a bounded execution lifecycle, a verification command and a delivery/evidence record. Add parallel workers only when real tasks contain sufficiently independent units.

---

## 3. Architecture Decisions (ADRs)

| ID | Decision | Rationale | Consequence |
|---|---|---|---|
| ADR-001 | Tauri 2 desktop shell | Small desktop distribution; native Rust host; suitable for local-first app | Keep frontend permissions narrow; do not expose arbitrary shell execution to WebView |
| ADR-002 | React + TypeScript + Vite | Familiar component ecosystem and fast UI iteration | Keep provider/process logic out of frontend |
| ADR-003 | Rust local runtime in v1 | Spawns and supervises provider processes, owns persistence, provider adapters and event ingestion in one trusted layer | Backend modules need typed interfaces and async process supervision |
| ADR-004 | SQLite as local system of record | Simple local persistence and transactional updates | Use migrations, WAL, foreign keys and append-only event records |
| ADR-005 | Task and AgentSession are separate entities | A task may use multiple sessions; sessions may be unassigned | Link entities; do not flatten them into one record |
| ADR-006 | Adapter pattern for providers | Provider APIs/protocols differ and evolve | Normalize common semantics but preserve raw provider payloads and capability gaps |
| ADR-007 | Managed sessions first; observed sessions opt-in | Stronger control and reliable event stream for sessions AAOP owns | UI must clearly distinguish managed vs observed capabilities |
| ADR-008 | No cloud backend in MVP | Local-first/privacy and lower operational complexity | All data remains on the user's machine unless the user deliberately exports it |
| ADR-009 | Append-only event history plus relational projections | Auditability and recovery without adopting full event sourcing | Update current state and append event in one DB transaction |
| ADR-010 | No autonomous multi-agent orchestrator in MVP | Avoid building framework complexity before validating single-agent operations | Add graph and worker orchestration only in later phases |
| ADR-011 | No arbitrary shell strings | Prevent command injection and ambiguous process execution | Use executable path + argument vector + working directory + explicit environment policy |
| ADR-012 | Unknown provider capability means unsupported | Avoid misleading controls | Hide/disable unsupported controls with a reason |
| ADR-013 | Per-task Git worktree isolation in MVP | Target users run several agents on one repository; a shared working tree lets agents overwrite each other and makes artifact fingerprints ambiguous | `git worktree add` under app-data `worktrees/`, branch `aaop/<task-slug>-<short-id>` from a recorded `base_ref`; never auto-merge; after creation, run the project's worktree setup preset (copy listed files, then setup commands); a setup failure blocks the task. AAOP never commits in the worktree: the task artifact is the working-tree diff against `base_ref`. Removing a worktree requires user confirmation and is refused if it has uncommitted changes unless the user explicitly forces it. Non-Git projects run in place, limited to one active session per project |
| ADR-014 | Headless tool-permission prompts answered in the AAOP UI | In `claude -p` nobody can answer a prompt; without a bridge, tools are silently denied or permissions must be bypassed | Launch with `--permission-prompts host` + `--permission-prompt-tool mcp__aaop__approve` + `--mcp-config` pointing at the AAOP-owned `aaop-permission-mcp` stdio helper. Bridge is **fail-closed**: app unavailable or timeout ⇒ deny. Static `--permission-mode` + allow/deny lists remain as fallback |
| ADR-015 | Managed sessions detached from the app process | Sessions must survive app quit/crash; a pipe-based child dies or loses output when the parent goes away | Spawn with stdout/stderr redirected to per-session files, stdin = null, new process group. AAOP tails the files and persists byte offsets. Follow-up instructions use provider resume in a new process, not stdin |
| ADR-016 | Local helper IPC over a `0600` Unix domain socket | Simpler and safer than loopback TCP + bearer token; no credential to store or leak | Socket lives in app-data; receiver checks peer UID; shared by hook helper and permission helper. Windows needs a named-pipe equivalent later |
| ADR-017 | Tailwind CSS + shadcn/ui themed from the AAOP design system tokens | Accessible primitives (Radix) without a heavy component framework; the design system already defines tokens and component anatomy | `tokens.json` from the design system is the single source of colour, type, spacing and radius, mapped to CSS variables for both themes; shadcn components are copied into the repo and restyled, never used with default styling. See `docs/adr/0017-ui-stack.md` |
| ADR-018 | The permission helper is the AAOP app binary run in helper mode | No separate sidecar to bundle, sign and keep in version step with the app; Claude Code starts it from the per-session MCP config | `aaop-desktop --aaop-permission-mcp --socket … --session … --timeout-seconds …` serves MCP on stdio and opens no window. See `docs/adr/0018-permission-helper-binary.md` |
| ADR-019 | The observer hook helper is the AAOP app binary run with `--aaop-hook` | Same reasons as ADR-018; one binary, one protocol version | Exec-form `async` command hooks in `.claude/settings.local.json`; the helper always exits 0 and prints nothing. See `docs/adr/0019-hook-helper-binary.md` |
| ADR-020 | Codex runs through `codex exec --json`, not the app-server | Keeps Codex sessions detached (ADR-015); a stdio JSON-RPC server dies with the app | No interactive approvals for Codex yet; sandbox `workspace-write` in the task worktree. See `docs/adr/0020-codex-exec-not-app-server.md` |
| ADR-021 | Tasks are conversations; the user finishes them | Real work takes several turns; a single headless turn should not end the task | A finished or stopped turn goes `waiting_for_input`; follow-ups resume the conversation (no extra attempt); Finish runs verification. See `docs/adr/0021-tasks-are-conversations.md` |
| ADR-022 | Plans: semi-automatic orchestration with human merge gates | A design document needs milestones, dependent and parallel steps, and later steps need earlier code | A planning agent proposes, the user approves; steps run in dependency order up to `max_parallel` from the plan branch; the user merges each checked step and approves each milestone. See `docs/adr/0022-plans-semi-automatic-orchestration.md` |
| ADR-025 | Approval rules and automatic approval | Every request needed a click; users want to mark commands high risk and let low-risk ones through | Always ask / Allow rules matched per simple command; per-project Off / My allow rules only / Low risk; high risk and commands AAOP cannot fully read are never automatic; decisions recorded as `auto`. See `docs/adr/0025-approval-rules-and-automatic-approval.md` |
| ADR-026 | Exact allow for commands AAOP cannot read | Users want to let a repeated `find -exec sh -c …` through after reading it | Only an allow rule that is exactly that command (as written, pipeline and here-document included) covers such a part; broad rules never do; the UI warns before adding. See `docs/adr/0026-exact-allow-for-opaque-commands.md` |
| ADR-030 | A merged step's branch holds its work; empty branches can go with their worktree | Merged steps looked uncommitted and their branches stayed empty, so clean-up warned wrongly and branches piled up | After a merge the step branch moves to the snapshot and the index follows (files untouched); old merges fixed once at start-up; removing a worktree can delete a branch that holds nothing unmerged. See `docs/adr/0030-step-branches-hold-merged-work.md` |
| ADR-031 | Request changes at a milestone; Reopen can ask questions first | A defect found when trying a milestone could only be approved; reopening skipped the interviewer | A fix step joins the milestone and the gate comes back; reopening can run Clarify and update REQUIREMENTS.md; the reviewer reads it. See `docs/adr/0031-request-changes-and-reopen-with-questions.md` |
| ADR-032 | A graph view of a plan, with milestones as columns | A long plan was hard to follow as a list; a first graph drew every dependency and was unreadable on a real plan | List / Graph toggle; milestones as columns, only direct dependencies drawn, what it waits for, ready steps and critical path, details beside the graph; React Flow loaded lazily. See `docs/adr/0032-plan-graph.md` |
| ADR-029 | Clarify before planning | Vague briefs and documents made the planner guess, and wrong guesses meant rework | A read-only interviewer asks up to 3 rounds of multiple-choice questions (or the user skips); AAOP writes `docs/plan/REQUIREMENTS.md` on the plan branch, which the planner follows over other documents. See `docs/adr/0029-clarify-before-planning.md` |
| ADR-028 | Reopening a done plan; final review by the user; criteria by check; milestone-gate checks | Done was final, so feedback after trying the result meant a new task or plan off the plan branch; with auto merge a plan could end without the user | Reopen with changes adds one or more milestones in a new round on the same branch (finished ones locked); the last open milestone waits for the user unless Final review is off. Criteria are `{text, check: test|review|you}`, milestones carry a `checklist`, the reviewer answers per criterion; presets have `run_at` (`every_step` or `milestone_gate`). See `docs/adr/0028-reopen-plans-and-final-review.md` |
| ADR-027 | Sandboxed shell for Claude Code sessions (accepted) | Approval rules guess from command text; most waiting requests are commands AAOP cannot read | Opt-in per project: launch with Claude Code's OS sandbox (`--settings`, auto-allow off); AAOP allows sandboxed Bash automatically except Always ask and high risk, and judges `dangerouslyDisableSandbox` requests as today. Implemented: migration 0014, `projects.sandbox_*`, `agent_sessions.sandboxed`, `evaluate_in`. See `docs/adr/0027-sandboxed-shell.md` |
| ADR-024 | Plan automation | Without checks, every step needed a manual accept; every merge and milestone needed the user | Per-plan settings: accept unchecked steps the reviewer approved (default on); merge ready steps and approve milestones whose plan-branch checks did not fail (default off). See `docs/adr/0024-plan-automation.md` |
| ADR-023 | Generated files are not part of the artifact | Checks that write caches were "mutated artifacts", and caches reached plan branches | Fingerprints and plan snapshots leave out a fixed list of caches and OS/editor litter (not build outputs); projects AAOP creates start with a `.gitignore`. See `docs/adr/0023-generated-files-are-not-the-artifact.md` |

### 3.1 Technology baseline

Use current stable versions available when implementation begins, then pin exact versions in lockfiles. Do not use floating dependency ranges for production builds.

**Frontend**

- Tauri 2.
- React.
- TypeScript with strict mode.
- Vite.
- TanStack Query for backend query/cache state.
- Zustand only for ephemeral UI state (selected project, selected session, active filters, panel state).
- Tailwind CSS + shadcn/ui (Radix), themed from the design system tokens (ADR-017).
- Recharts or a similarly light chart library only when actual usage data is available.

**Backend**

- Rust stable.
- Tauri commands/events.
- Tokio for async runtime and child-process supervision.
- **rusqlite** (bundled SQLite) accessed through `tokio::task::spawn_blocking` / a small connection pool; `rusqlite_migration` or equivalent for migrations.
- Serde/serde_json for serialization.
- UUIDs for application-owned IDs.
- **chrono** for UTC timestamps.
- `notify` (or bounded polling fallback) for tailing session log files.
- `tracing` for structured diagnostics.
- `thiserror` / `anyhow` for typed error boundaries.
- `git2` is optional; the `git` CLI may be invoked only through safe argument arrays for v1 Git status/diff operations.

Avoid adding a general workflow engine, Redis, PostgreSQL, Kafka, Kubernetes, Docker orchestration or a cloud backend to v1.

---

## 4. High-Level System Architecture

### 4.1 Component diagram

```mermaid
flowchart TB
    subgraph Desktop[Desktop Application]
      UI[React UI]
      IPC[Tauri Commands and Events]
      APP[Application Services]
      DOMAIN[Domain Model and Policies]
      EVENTBUS[Internal Event Bus]
      STORE[(SQLite Repository)]
      FILES[(Local Log and Artifact Store)]
      PROC[Process Supervisor]
      VERIFY[Verification Runner]
      RECOVERY[Recovery/Reconciliation]
      PROVIDERS[Provider Adapter Registry]
      WORKTREE[Worktree Manager]
      LOCALIPC[Local IPC Receiver - Unix socket]
      TAILER[Session Log Tailer]
    end

    subgraph Helpers[AAOP-owned helper executables]
      PERMMCP[aaop-permission-mcp - MCP stdio]
      HOOK[aaop hook helper]
    end

    CLAUDE[Claude Code CLI - detached process]
    CODEX[Codex CLI / App Server]
    GEMINI[Gemini CLI]

    UI <--> IPC
    IPC <--> APP
    APP --> DOMAIN
    APP -- "1. commit events + projection + offsets" --> STORE
    APP -- "2. publish after commit" --> EVENTBUS
    EVENTBUS --> IPC

    APP --> WORKTREE
    APP --> PROC
    APP --> VERIFY
    APP --> RECOVERY
    PROVIDERS -- argv --> PROC
    WORKTREE -. cwd .-> PROC
    PROC -. spawns detached .-> CLAUDE
    PROVIDERS -. Milestone 8 .-> CODEX
    PROVIDERS -. Milestone 8 .-> GEMINI

    CLAUDE -- stdout/stderr --> FILES
    FILES --> TAILER
    TAILER -- "complete lines + byte offsets" --> PROVIDERS
    PROVIDERS -- "normalized events + offsets" --> APP
    VERIFY -- "runs + logs" --> APP
    RECOVERY -- "reconciled state" --> APP

    CLAUDE -. spawns .-> PERMMCP
    PERMMCP <-- "request / decision" --> LOCALIPC
    HOOK -. Milestone 6 .-> LOCALIPC
    LOCALIPC <--> APP
```

Reading the diagram:

- **Write order:** every event, from any source, reaches the application service first and is committed to SQLite (events, projection and log offsets in one transaction); only then is it published on the internal bus and forwarded to the UI (§8.3).
- **Launch:** the adapter builds the argv, the worktree manager supplies the cwd and the process supervisor spawns the detached provider. AAOP does not talk to the provider directly afterwards; it reads the provider's output files.
- **Permission loop:** `claude` starts the permission helper itself; requests and decisions travel both ways over the local socket (§7.5.1).

### 4.2 Responsibilities

#### React UI

- Renders dashboard, projects, tasks, sessions, event timeline, logs, verification results and settings.
- Calls typed Tauri commands for operations.
- Subscribes to Tauri events for live updates.
- Does not access the filesystem or spawn commands directly.
- Does not implement business state transitions independently.

#### Tauri IPC layer

- Defines an allowlisted command surface.
- Validates all inputs before calling application services.
- Converts domain errors into stable frontend error objects.
- Emits typed application events to the WebView.
- Does not expose a generic `exec(command)` function.

#### Application services

Use-case layer: `CreateTask`, `LaunchSession`, `InterruptSession`, `ResumeSession`, `AppendProviderEvent`, `RunVerification`, `ApproveOperation`, `RecoverOnStartup`, etc.

#### Domain layer

Contains provider-independent types, task/session state machines, validation, capabilities, budgets, verification verdicts and event contracts. It must not depend on Tauri or concrete provider CLIs.

#### Provider adapters

Convert provider-specific commands/protocol events into the normalized domain model. They also advertise capabilities. Provider-specific raw payloads are retained for diagnostics when safe.

#### Process supervisor

Spawns detached provider processes (ADR-015) and tracks PID, process group ID, process start time, exit status and termination reason. Because the process is not a pipe-connected child, exit status is obtained from the provider's final structured event and/or OS process status where available; if neither is available after the process disappears, the outcome is `unknown`. Never assumes that a persisted PID alone proves process identity after restart.

#### Session log tailer

Follows each active session's stdout/stderr files, hands complete lines to the provider parser, and persists the consumed byte offset in the same transaction as the resulting events. Partial trailing lines are kept until a newline arrives or the session ends.

#### Worktree manager

Creates, lists and (with confirmation) removes per-task Git worktrees (ADR-013). `git worktree remove` does not delete the branch: branch deletion is a separate, confirmed step (`git branch -d`; `-D` only with explicit confirmation). Records `base_ref`, branch name and worktree path on the task. Never deletes a branch or worktree containing unmerged or uncommitted work without explicit user confirmation.

A fresh worktree contains only tracked files: no `node_modules`, `.env`, build caches or other ignored files. After creating a worktree, the manager applies the project's **worktree setup preset** (`project_worktree_setup`, §9.2):

1. Copy each path in `copy_files` from the project root into the same relative path in the worktree. Only relative paths inside the project root are accepted: no absolute paths, no `..`, and symlinks that resolve outside the root are refused. Existing files in the worktree are never overwritten; file mode is preserved. File contents are never shown in the UI or logs (these are often secrets such as `.env`).
2. Run each entry in `setup_commands` in order (executable + argv, cwd = worktree, per-command timeout), with stdout/stderr captured to a setup log.
3. On any failure, the task moves to `blocked` with `status_reason = worktree_setup_failed` and a link to the setup log. The user fixes the preset or the environment and relaunches.

**No auto-commit.** AAOP does not commit in the worktree. The task's code artifact is an `artifact` of kind `diff` computed from `base_ref` to the current working tree (tracked changes plus untracked, non-ignored files), stored with its fingerprint (§11.4). If the agent commits on the task branch anyway, the fingerprint remains correct because it includes the `HEAD` SHA. The default permission policy denies pushes (`Bash(git push:*)`) and branch switching away from the task branch, and the default contract keeps "Do not commit or push without approval".

#### Local IPC receiver

Listens on a `0600` Unix domain socket in app-data (ADR-016). Accepts only typed messages from AAOP-owned helpers: permission requests (from `aaop-permission-mcp`) and observation events (from the hook helper, the app binary with `--aaop-hook`, ADR-019; Milestone 6).

#### Persistence

SQLite is the source of truth for tasks, sessions, state projections, event history, artifacts, verification runs, provider installations and user settings.

#### Recovery service

Runs on app startup and when a session exits unexpectedly. It reconciles persisted session state with the actual process and provider state when queryable.

### 4.3 Runtime lifecycle

1. Tauri starts.
2. Open application-data directory and SQLite database.
3. Apply migrations.
4. Initialize event bus and repositories.
5. Run startup recovery/reconciliation.
6. Probe configured provider installations.
7. Load project/task/session summaries.
8. Render the UI and stream live updates.
9. On app shutdown, apply a configured policy to managed processes. Default: **leave sessions running** (they are detached) and tell the user that permission requests will be denied while AAOP is closed; offer "stop all sessions" as an explicit option.

**v1 background behavior:** Managed sessions keep running when AAOP is quit, force-quit or crashes, because they write to files rather than to pipes owned by the app. While AAOP is not running: no live UI, no event ingestion (output accumulates in the log files) and permission requests are denied by the fail-closed bridge. On next start, AAOP resumes tailing from the saved offsets and reconciles state (§12.1). Keep a system-tray option where supported so the app can stay alive when its window is closed.

---

## 5. Domain Model

### 5.1 Entity relationship overview

```mermaid
erDiagram
    PROJECT ||--o{ TASK : contains
    PROJECT ||--o{ AGENT_SESSION : scopes
    TASK ||--o{ TASK_SESSION : uses
    AGENT_SESSION ||--o{ TASK_SESSION : linked_to
    AGENT_SESSION ||--o{ AGENT_EVENT : emits
    TASK ||--o{ TASK_EVENT : records
    TASK ||--o{ ARTIFACT : produces
    TASK ||--o{ VERIFICATION_RUN : verifies
    TASK ||--o{ APPROVAL : requests
    TASK ||--o{ CHECKPOINT : snapshots
    PROVIDER_INSTALLATION ||--o{ AGENT_SESSION : launches
    PROJECT ||--o{ PROJECT_VERIFICATION_COMMAND : defines
    PROJECT ||--o| PROJECT_WORKTREE_SETUP : configures
    PROJECT ||--o{ VERIFICATION_RUN : scopes
    PROJECT_VERIFICATION_COMMAND ||--o{ VERIFICATION_RUN : instantiates
    AGENT_SESSION ||--o{ APPROVAL : raises
    AGENT_SESSION ||--o{ ARTIFACT : produces
    TASK ||--o{ AGENT_EVENT : correlates
```

All `||--o{` links from an optional parent (for example `AGENT_SESSION` to `APPROVAL`, or `PROJECT` to `TASK`) are nullable foreign keys in §9.2: a child may exist without that parent.

### 5.2 Project

A local repository or working directory tracked by AAOP.

Fields:

- `id`: UUID.
- `name`: user-visible name.
- `root_path`: canonical absolute path.
- `display_path`: original path for UI display.
- `git_remote_url`: optional; do not require a remote.
- `default_branch`: optional.
- `created_at`, `updated_at`.
- `archived_at`: nullable.

Rules:

- Canonicalize paths before persistence.
- Require the directory to exist and be readable.
- Detect whether it is a Git repository; non-Git project may be supported but Git-specific features are unavailable.
- A project path is not a shell argument fragment; it is passed as the process working directory.

### 5.3 Task

Represents intent and outcome, not one process run.

Fields:

- `id`: UUID.
- `project_id`: nullable for project-independent tasks.
- `title`: short summary.
- `description`: human-readable context.
- `objective`: required string.
- `constraints_json`: JSON array of strings/structured constraints.
- `acceptance_criteria_json`: JSON array of criteria.
- `delivery_requirements_json`: JSON array.
- `requirements_version`: integer; increments when contract changes.
- `status`: task state enum.
- `phase`: `plan | investigate | implement | verify | deliver | unknown`.
- `priority`: `low | normal | high`.
- `budget_max_attempts`: nullable integer.
- `budget_max_duration_seconds`: nullable integer.
- `budget_max_cost_usd`: nullable numeric; provider-reported and labelled estimated. Claude Code reports cost only in the final `result` event, so this limit is checked **between runs** (before launching a retry/follow-up), never mid-run. Use `budget_max_duration_seconds` to stop a run in progress.
- `base_ref`: nullable; Git commit SHA the task worktree was created from.
- `branch_name`: nullable; e.g. `aaop/fix-login-3f2a9c`.
- `worktree_path`: nullable; canonical path of the task worktree. Null for non-Git projects (run in place).
- `permission_policy_json`: permission mode, allow/deny tool lists and bridge setting used for launches (see §7.5.1).
- `created_at`, `updated_at`, `started_at`, `completed_at`.

Contract rules:

- A task may be created in `draft` with incomplete fields.
- It cannot be launched until objective is non-empty and a launchable contract is valid.
- Acceptance criteria can be versioned; editing them after a successful verification invalidates the previous task-level success verdict.
- Store hypotheses/confirmed facts/rejected hypotheses as structured task notes or checkpoint state, not by mutating requirements.

### 5.4 AgentProvider / ProviderInstallation

`AgentProvider` is a provider type (`claude_code`, `codex`, `gemini_cli`).

`ProviderInstallation` is a detected or configured executable installation.

Fields:

- `id`: UUID.
- `provider`: enum/string.
- `executable_path`: absolute path.
- `version`: detected version string, nullable.
- `availability`: `available | missing | invalid | needs_auth | unknown`.
- `capabilities_json`: provider capability snapshot for detected version.
- `last_probed_at`.
- `created_at`, `updated_at`.

Never store provider API keys or login credentials. Use the provider's existing authentication mechanism. AAOP may detect authentication availability only through a safe documented probe; otherwise show `unknown`.

### 5.5 AgentSession

Represents one actual provider session or one managed process execution.

Fields:

- `id`: UUID (AAOP ID).
- `provider_installation_id`: nullable if external/unknown.
- `provider`: provider enum.
- `provider_session_id`: nullable provider-native session/thread ID.
- `project_id`: nullable.
- `origin`: `managed | observed | imported`.
- `control_mode`: `owned_process | provider_api | observe_only`.
- `status`: session state enum.
- `status_reason`: nullable text.
- `executable_path_snapshot`.
- `working_directory`.
- `process_id`: nullable.
- `process_group_id`: nullable; signals are sent to the group (ADR-015).
- `process_started_at`: nullable; used with PID to reduce PID-reuse errors.
- `stdout_offset`, `stderr_offset`: bytes of each log file already ingested; committed with the events they produced.
- `permission_bridge`: `aaop_mcp | static | none`.
- `started_at`, `last_activity_at`, `ended_at`.
- `exit_code`: nullable.
- `model_name`: nullable.
- `usage_json`: nullable structured provider usage.
- `capabilities_snapshot_json`: snapshot of capabilities at launch/observation time.
- `stdout_log_path`, `stderr_log_path`, `transcript_path`: nullable.
- `created_at`, `updated_at`.

### 5.6 TaskSession link

Fields:

- `task_id`.
- `session_id`.
- `role`: `primary | investigation | implementation | review | verification | other`.
- `linked_at`.
- `linked_by`: `user | orchestrator`.

A task may have many sessions. A session may be linked to more than one task only if explicitly supported and clearly shown; default UI behavior should link a session to at most one active task to avoid ambiguous ownership. If the implementation enforces one-to-many at MVP, document that as an initial constraint.

**Which session drives task status:** at most one linked session per task is `primary` at a time. Only the primary session's lifecycle drives task transitions (§6.1). Sessions in other roles append events and artifacts but do not change task status. Launching a new primary session (retry/resume) demotes the previous primary to `other`. All sessions of a task run in the task's worktree.

### 5.7 AgentEvent

Append-only, normalized event record.

Required common fields:

- `id`: UUID.
- `session_id`: nullable for provider discovery/system events.
- `task_id`: nullable.
- `provider`.
- `provider_event_id`: nullable.
- `event_type`: normalized enum.
- `source`: `stdout | stderr | hook | app | provider_api | recovery | verification`.
- `occurred_at`: provider event timestamp if available.
- `received_at`: AAOP UTC timestamp.
- `sequence_no`: monotonically increasing per AAOP session when possible.
- `summary`: short user-facing summary.
- `payload_json`: normalized event payload.
- `raw_payload_ref`: nullable path/reference to separately stored raw payload.
- `dedupe_key`: nullable unique key for deduplication.

Recommended normalized event types:

- `session.started`
- `session.resumed`
- `session.status_changed`
- `session.waiting_for_input`
- `session.waiting_for_approval`
- `session.interrupted`
- `session.completed`
- `session.failed`
- `assistant.message`
- `assistant.message_delta` (optional; avoid persisting every token unless needed)
- `tool.started`
- `tool.completed`
- `tool.failed`
- `file.changed`
- `command.started`
- `command.completed`
- `usage.updated`
- `notification.received`
- `provider.warning`
- `environment.failure`
- `verification.started`
- `verification.completed`
- `recovery.reconciled`
- `unknown.provider_event`

Preserve provider-specific event names in `payload_json.provider_event_type` and keep raw payload when safe. Never discard unknown event types silently.

### 5.8 TaskEvent

Append-only task-level event for contract and task state changes. Examples:

- `task.created`
- `task.contract_updated`
- `task.queued`
- `task.started`
- `task.phase_changed`
- `task.blocked`
- `task.verification_passed`
- `task.verification_failed`
- `task.budget_exhausted`
- `task.stalled`
- `task.completed`
- `task.cancelled`

### 5.9 Artifact

Represents output or evidence produced by work.

Fields:

- `id`: UUID.
- `task_id`, `session_id`: nullable links.
- `kind`: `file | diff | commit | branch | pull_request | test_report | log | screenshot | other`.
- `name`.
- `uri_or_path`.
- `version_fingerprint`: e.g. Git commit SHA, diff hash, or file hash.
- For a task worktree, the primary code artifact is kind `diff`, computed from the task's `base_ref` to the current working tree, including untracked non-ignored files.
- `metadata_json`.
- `created_at`.

### 5.10 VerificationRun

Fields:

- `id`: UUID.
- `task_id`.
- `project_id`.
- `command_name`.
- `argv_json`: argument array, not a shell string.
- `working_directory`.
- `artifact_fingerprint`: version of code/artifact verified, captured before the command runs.
- `artifact_fingerprint_after`: captured after the command exits.
- `status`: `queued | running | passed | failed | environment_failure | timed_out | cancelled | mutated_artifact`.
- `exit_code`: nullable.
- `stdout_log_path`, `stderr_log_path`.
- `started_at`, `ended_at`.
- `summary`.

A verification pass is valid only for the recorded artifact fingerprint and relevant environment metadata. If the artifact changes, the old pass is historical evidence, not current proof.

### 5.11 Approval

Fields:

- `id`: UUID.
- `task_id`: nullable; null when the request comes from a session not linked to a task.
- `session_id`: nullable; required for `provider_tool_permission`. At least one of `task_id`/`session_id` is set.
- `request_id`: nullable, unique; for `provider_tool_permission` it is the provider's `tool_use_id` (Claude Code passes it to the prompt tool), so a request re-sent after a reconnect maps to the same approval.
- `operation_type`: `provider_tool_permission | run_command | modify_settings | install_hook | create_worktree | remove_worktree | commit | push | merge | release | other`.
- `operation_payload_json`: for `provider_tool_permission`, the exact tool name and tool input as received from the provider.
- `artifact_fingerprint`: nullable but required for approvals concerning a code artifact.
- `evidence_refs_json`.
- `risk_level`: `low | medium | high | critical`.
- `status`: `pending | approved | rejected | expired | cancelled`.
- `requested_at`, `decided_at`.
- `timeout_at`: nullable; after this time the request is auto-denied.
- `decision_source`: nullable; `user | timeout | app_unavailable | policy`.
- `decision_note`.

### 5.12 Checkpoint

A durable snapshot of task-level execution knowledge.

Fields:

- `id`: UUID.
- `task_id`.
- `version`.
- `phase`.
- `confirmed_json`.
- `rejected_hypotheses_json`.
- `next_steps_json`.
- `unverified_json`.
- `artifact_refs_json`.
- `contract_version`.
- `created_at`.

Checkpoint updates must use optimistic concurrency (`version`) or a transaction to prevent accidental overwrites.

**Where checkpoint content comes from.** A checkpoint is the compact "what we know so far" package that a new session reads instead of the previous transcript (§10.3, §12.3). Provider CLIs do not emit these fields by themselves, so every entry carries a `source` and AAOP assembles a checkpoint from three sources:

1. **App-derived (trusted):** facts AAOP observed directly, such as changed files (from the worktree diff), verification runs and their verdicts, artifact fingerprints, session outcome and stop reason.
2. **Agent-reported (unverified):** the task prompt asks the agent to end its run with a fenced JSON block (`aaop_checkpoint`) listing confirmed facts, rejected hypotheses, next steps and open questions. AAOP parses it from the final result if present. These entries are stored with `source = agent` and shown as unverified. A missing or malformed block is not an error.
3. **User-confirmed:** the user can edit, promote (agent → confirmed) or delete entries in the UI. Each change creates a new checkpoint version.

A checkpoint is created automatically when a primary session ends. Agent-reported entries never modify the task contract (§10.4).

---

## 6. State Machines

### 6.1 Task lifecycle

Allowed states:

- `draft`
- `ready`
- `queued`
- `running`
- `waiting_for_input`
- `waiting_for_approval`
- `blocked`
- `verifying`
- `succeeded`
- `failed`
- `stalled`
- `budget_exhausted`
- `completed_unverified`
- `accepted_manual`
- `cancelled`

Suggested transition model:

```mermaid
stateDiagram-v2
  [*] --> draft
  draft --> ready: contract valid
  ready --> draft: contract made invalid
  ready --> queued: launch requested
  queued --> running: primary session started
  queued --> failed: launch failed (spawn error)
  queued --> blocked: worktree setup failed
  blocked --> queued: setup fixed, relaunch

  running --> waiting_for_approval: permission request pending
  waiting_for_approval --> running: approved / denied / timed out
  running --> waiting_for_input: provider needs user input
  waiting_for_input --> running: input supplied / resumed
  waiting_for_input --> queued: user sends a follow-up (same attempt)
  waiting_for_input --> verifying: user finishes, presets exist
  waiting_for_input --> completed_unverified: user finishes, no presets
  running --> blocked: dependency or app-level decision (not tool permission)
  blocked --> running: unblocked

  running --> verifying: primary session ended OK, presets exist
  running --> completed_unverified: primary session ended OK, no presets
  running --> failed: primary session failed or crashed
  running --> failed: user closes after checking (session unknown or ended)
  waiting_for_approval --> failed: session died while waiting
  running --> stalled: user accepts stall suggestion
  running --> budget_exhausted: limit reached
  waiting_for_approval --> budget_exhausted: limit reached
  verifying --> budget_exhausted: limit reached

  verifying --> succeeded: all required checks pass
  verifying --> failed: a required check failed
  verifying --> blocked: verification environment failure
  blocked --> verifying: environment fixed, re-run checks
  verifying --> completed_unverified: no check produced valid evidence
  verifying --> queued: user requests correction run

  completed_unverified --> accepted_manual: user accepts with note
  completed_unverified --> queued: user requests another run
  completed_unverified --> verifying: user re-runs checks
  ready --> verifying: user checks without a launch (plan branch)
  succeeded --> verifying: user re-checks the current artifact
  accepted_manual --> verifying: user re-checks the current artifact
  failed --> verifying: user re-runs checks
  failed --> queued: explicit retry
  stalled --> queued: explicit retry
  budget_exhausted --> queued: explicit retry, optionally raised budget
  succeeded --> ready: contract edited (success invalidated)
  accepted_manual --> ready: contract edited

  running --> cancelled: user stops (after process exit confirmed)

  succeeded --> [*]
  accepted_manual --> [*]
  cancelled --> [*]
```

Rules:

- `succeeded` is terminal for a given contract version. If the contract is edited, transition to `ready` (or `draft` if the edited contract is no longer launchable) and invalidate current success. The same applies to `accepted_manual`.
- `blocked` covers two cases: (a) while running, a missing dependency or an AAOP-level decision; (b) after `verifying`, a verification **environment** failure (missing executable, unavailable service). Tool-permission waits are `waiting_for_approval`, never `blocked`. A test failing is `failed`, not `blocked`.
- The time budget is checked in every active state (`running`, `waiting_for_approval`, `waiting_for_input`, `blocked`, `verifying`); the attempt and cost budgets are checked between runs, before a retry or follow-up is launched (§5.3). The diagram shows the three most common `budget_exhausted` sources.
- **Cancellation:** every state except `succeeded`, `accepted_manual` and `cancelled` can move to `cancelled` on explicit user request. The diagram draws only `running → cancelled` to stay readable. From an active state (`running`, `waiting_for_*`, `blocked` with a live session, `verifying`), the transition is applied only after the provider or verification process exit is confirmed.
- `failed`, `stalled`, `budget_exhausted` and `completed_unverified` are not verified success.
- A provider saying “done” does not automatically transition the task to `succeeded`; verification must pass or the user must explicitly accept a manual-evidence path.
- If no verifiable evidence is configured, finish as `completed_unverified`. A user may move it to `accepted_manual` with a required note and an audited `task.accepted_manual` event; `accepted_manual` is never displayed as verified success.
- **Trigger for leaving `running`:** only the primary session (§5.6) drives this. When it ends with a successful provider result, go to `verifying` if the project has at least one verification preset selected for the task, otherwise to `completed_unverified`. A failed provider result or crash goes to `failed`; an uncertain outcome leaves the task `running` with the session `unknown` until reconciled.
- **Stall policy:** a stall is *suggested* (UI badge + `task.stall_suggested` event), not applied automatically, when either (a) no provider event arrives for N minutes (default 10, configurable per task) while the process is alive, or (b) the same tool is called with identical input K times in a row (default 3). The user confirms to move the task to `stalled`.
- **Re-running checks** without a new agent run is a user action: `completed_unverified → verifying` and `failed → verifying` (added in v1.2, Milestone 5), as well as `blocked → verifying`. Cancelling a verification moves `verifying → completed_unverified`.
- **Retries are manual in MVP.** `verifying → queued`, `stalled → queued`, `failed → queued`, `budget_exhausted → queued` and `completed_unverified → queued` all require an explicit user action and count against `budget_max_attempts`.
- `waiting_for_approval` mirrors the primary session's pending permission request (§7.5.1).

### 6.2 Agent session lifecycle

Allowed states:

- `discovering`
- `starting`
- `running`
- `waiting_for_input`
- `waiting_for_approval`
- `idle`
- `interrupting`
- `interrupted`
- `completed`
- `failed`
- `unknown`

`idle` means provider is alive but has no current work or is between turns; it is not necessarily completed.

**Managed session (AAOP launched it):**

```mermaid
stateDiagram-v2
  [*] --> starting: row persisted, then spawn
  starting --> running: process alive, first event read
  starting --> failed: spawn error or exit before any event
  running --> waiting_for_approval: bridge request received
  waiting_for_approval --> running: decision delivered
  running --> interrupting: user requests stop
  waiting_for_approval --> interrupting: user requests stop
  interrupting --> interrupted: process gone (graceful or forced)
  interrupting --> completed: final result arrived before exit
  running --> completed: final result success, process gone
  running --> failed: final result error, or non-zero exit known
  running --> unknown: process gone, no final result, exit unknown
  running --> unknown: AAOP restarted, identity cannot be confirmed
  starting --> unknown: AAOP restarted before PID was recorded
  waiting_for_approval --> unknown: AAOP restarted, identity cannot be confirmed
  unknown --> running: identity confirmed on restart, tailer re-attached
  unknown --> completed: remaining log contains final success result
  unknown --> failed: remaining log contains final error result
  completed --> [*]
  failed --> [*]
  interrupted --> [*]
```

**Observed session (hooks only):**

```mermaid
stateDiagram-v2
  [*] --> discovering: first hook event
  discovering --> running: activity event
  discovering --> idle: first event seen ends a turn
  discovering --> completed: session end event
  running --> idle: turn finished
  idle --> running: new prompt
  running --> unknown: no event for N minutes mid-turn
  unknown --> running: events resume
  unknown --> idle: turn finished event
  unknown --> completed: session end event
  idle --> completed: session end event
  running --> completed: session end event
```

Notes on the diagrams:

- Each managed headless run is one provider turn, so a managed session does not use `idle`; a follow-up is a new resumed session (§12.3).
- `unknown` is never shown as success. It leaves `unknown` only through evidence (identity check, a final result found in the log, or new events), never by timeout.
- Observed sessions can never enter `interrupting`; AAOP does not control them.
- An observed `idle` session stays `idle` however long it is quiet: silence between turns is normal. Only silence **in the middle of a turn** (after a prompt/tool event, before the turn-finished event) moves it to `unknown`.

Rules:

- Managed session state is primarily based on process lifecycle plus provider events.
- Observed session state is based on telemetry and may become `unknown` when events stop arriving.
- Do not infer `completed` from silence alone.
- If no provider event can distinguish waiting-for-input from idle, expose `idle/unknown` and state the source limitation.
- If process termination is requested but the process has not exited, remain `interrupting` until confirmed.
- A managed session enters `waiting_for_approval` when the permission bridge receives a request for it, and returns to `running` when the decision (approve, deny or timeout) has been delivered.
- In headless print mode with the permission bridge, `waiting_for_input` is normally not reachable: the provider either works or finishes its turn. Follow-up instructions start a resumed run (§12.3).

### 6.3 State projection

The event ingestion/application service must update the current session/task projection and append the corresponding event in the same database transaction. The event table is append-only; projections are mutable current state.


### 6.4 Plan and step lifecycle (ADR-022)

```mermaid
stateDiagram-v2
  [*] --> draft: plan created
  draft --> drafting: planning agent asked
  drafting --> draft: outline proposed (or none)
  draft --> active: user approves the outline
  active --> paused: user pauses
  paused --> active: user resumes
  active --> milestone_review: every step of the milestone merged or skipped
  milestone_review --> active: user approves, next milestone opens
  milestone_review --> done: user approves the last milestone
  done --> drafting: reopened with changes (ADR-028)
  draft --> done: reopening discarded
  draft --> cancelled
  active --> cancelled
  paused --> cancelled
  milestone_review --> cancelled
```

Steps (each is a task): `pending → running → awaiting_merge → merged`. The orchestrator starts a pending step when its dependencies are `merged` or `skipped`, its milestone is open and fewer than `max_parallel` steps run. Its turns are finished by the orchestrator so verification runs.
- If the user takes over the conversation, the step is `with_you`.
- A failed, blocked or unverified task makes it `needs_you`.
- A conflicted merge makes it `conflict`.
- `skipped` and `cancelled` settle it.
- `reviewing` is reserved for the reviewer agent (M9.2).

---

## 7. Provider Adapter Architecture

### 7.1 Core requirement

No UI component or task service may depend directly on Claude/Codex/Gemini event schemas. All provider integrations go through an adapter boundary.

### 7.2 Provider capability model

Capabilities must be represented explicitly and probed per executable/version.

Example capability shape:

```json
{
  "launch": true,
  "stream_events": true,
  "list_sessions": false,
  "resume_session": true,
  "send_message_to_running_session": false,
  "interrupt_managed_process": true,
  "stop_external_session": false,
  "observe_external_sessions": false,
  "approval_events": "supported_with_permission_bridge",
  "tool_events": "partial",
  "usage_metrics": "provider_reported"
}
```

Use tri-state/graded support where appropriate:

- `supported`
- `partial`
- `unsupported`
- `unknown`

Do not convert unknown to supported.

### 7.3 Adapter contract

Implement a provider-neutral Rust trait similar to:

```rust
#[async_trait]
pub trait ProviderAdapter: Send + Sync {
    fn provider_id(&self) -> ProviderId;

    async fn probe(&self, executable: &Path) -> Result<ProviderProbe>;

    fn capabilities(&self, probe: &ProviderProbe) -> ProviderCapabilities;

    async fn launch(
        &self,
        request: LaunchSessionRequest,
        event_sink: ProviderEventSink,
    ) -> Result<ManagedProcessHandle>;

    async fn resume(
        &self,
        request: ResumeSessionRequest,
        event_sink: ProviderEventSink,
    ) -> Result<ManagedProcessHandle>;

    async fn list_sessions(&self, request: ListSessionsRequest)
        -> Result<CapabilityResult<Vec<ProviderSessionSummary>>>;

    async fn interrupt(&self, handle: &ManagedProcessHandle)
        -> Result<CapabilityResult<()>>;

    fn parse_stdout_line(&self, line: &str) -> ProviderParseResult;

    fn parse_stderr_line(&self, line: &str) -> Option<ProviderDiagnostic>;
}
```

The exact Rust signature may be adjusted to fit idiomatic ownership/async behavior, but the semantic boundary must remain.

`CapabilityResult<T>` must distinguish:

- supported result;
- unsupported operation (with a machine-readable reason);
- provider error;
- environment error.

### 7.4 Provider adapter responsibilities

Each adapter must:

1. Detect the executable and provider version.
2. Validate that the requested flags/protocol are supported by that version.
3. Build a process invocation from executable + args + cwd + explicit environment overrides.
4. Parse stdout as provider JSON/JSONL where documented.
5. Capture stderr separately (never mix into JSON parser input).
6. Map provider events to normalized `AgentEvent` types.
7. Preserve raw provider event type and safe raw payload.
8. Extract session/thread ID and model/usage when the provider exposes them.
9. Report capability support and limitations.
10. Never fabricate token count, tool status, approval status, cost or completion.

### 7.5 Initial Claude Code adapter

Use the installed Claude Code CLI's documented non-interactive/print mode for a managed task session. The adapter should:

- Probe `claude --version` and `claude --help`, and record which of the flags below the installed version accepts. A flag that is not listed in `--help` (for example `--permission-prompt-tool` in 2.1.353) must be confirmed against the official documentation and a live probe before it is enabled; record the result in `docs/provider-notes/claude-code.md`.
- Pre-assign the provider session ID: generate a UUID and pass `--session-id <uuid>`, so the ID is known and persisted **before** spawn (§15.7) and recovery never depends on parsing it from output.
- Launch with an argv equivalent to:

  ```text
  claude -p <prompt>
         --output-format stream-json --verbose
         --session-id <uuid>
         --permission-mode <task policy mode>
         [--allowedTools ...] [--disallowedTools ...]
         --permission-prompts host
         --permission-prompt-tool mcp__aaop__approve
         --mcp-config <per-session JSON file in app-data>
         [--append-system-prompt <AAOP command guidance>]
  ```

  The guidance (`providers/claude_code/guidance.rs`, about 120 tokens) is advice that steers the agent toward commands AAOP can read: its own Edit/Write tools, plain commands without `$(…)`, heredocs or background jobs unless needed, the project's scripts for checks, git and network installs as separate commands. It is added only with the bridge, when the CLI lists the flag and the project keeps `projects.agent_guidance` on (default). AAOP still judges every request itself.

  with cwd = the task worktree (ADR-013), stdin = null, stdout/stderr = per-session files (ADR-015). `--output-format stream-json` with `-p` requires `--verbose` on current versions; verify per version.
- If the permission bridge is unavailable or disabled for the task, launch with `--permission-prompts none` plus the task's static permission mode and allow/deny lists, and record `permission_bridge = static`. Never default to `bypassPermissions`; it requires an explicit per-task user choice with a warning.
- Parse newline-delimited JSON events from the stdout file incrementally (via the tailer).
- Read stderr independently.
- Store final result, usage and cost metadata only if present in the structured output.
- Resume a previous provider session (`--resume <session-id>`) only when the supported CLI option and session identifier are confirmed by a provider capability probe. Follow-up instructions for a finished turn are sent this way, as a new detached process linked to the same task.
- Interrupt by signalling the process group, and mark the session `interrupted` only after the process is confirmed gone.

The adapter must not rely on undocumented private transcript file formats as its primary integration contract.

#### 7.5.1 Permission bridge (ADR-014)

```mermaid
sequenceDiagram
  autonumber
  participant C as claude -p
  participant M as aaop-permission-mcp
  participant A as AAOP runtime
  participant DB as SQLite
  participant U as User (AAOP UI)

  C->>M: call mcp__aaop__approve(tool_name, input)
  M->>M: request_id = tool_use_id, start timeout clock
  alt socket reachable
    M->>A: PermissionRequest(request_id, session_id, tool, input)
    A->>DB: upsert approval by request_id (pending, timeout_at), event, session waiting_for_approval
    A->>U: show tool, full input, task, worktree, time left
    alt user decides before timeout
      U->>A: approve or deny (scope, note)
      A->>DB: approval decided (decision_source user), event, session running
      A->>M: Decision(request_id, allow or deny)
      M->>C: allow, or deny with message
    else timeout reached
      M->>C: deny "no decision before timeout"
      A->>DB: approval expired (decision_source timeout), session running
    end
  else socket unreachable (AAOP not running)
    M->>C: deny "AAOP unavailable" (fail-closed)
  end

  opt AAOP restarts while a request is pending
    M->>A: reconnect, re-send PermissionRequest with same request_id
    A->>DB: upsert finds existing approval, no duplicate
    A->>U: show it again with remaining time
  end
```

Rules:

- `aaop-permission-mcp` is a small AAOP-owned executable started by Claude Code itself from the per-session `--mcp-config`. It is a child of `claude`, not of AAOP, so it keeps living across AAOP restarts and reconnects to the socket when AAOP comes back.
- **Fail-closed:** if the socket is unreachable, or no decision arrives before `timeout_at` (default 10 minutes, configurable), the helper returns deny with a clear message, and the approval is recorded with `decision_source = app_unavailable | timeout` when AAOP can record it.
- The user sees the exact tool name and full tool input. Approvals are scoped to one call by default; "allow this tool for the rest of the session" is an explicit choice that is recorded on the approval.
- v1 does not let the user edit the tool input; the only decisions are allow or deny (with an optional message to the agent).
- The decision is committed to SQLite **before** it is sent to the helper, so the audit record exists even if delivery fails.
- `request_id` is the `tool_use_id` that Claude Code passes to the prompt tool (verified on 2.1.353); approvals are upserted by it, so a request re-sent after a reconnect never creates a second approval.
- The timeout clock belongs to the helper. AAOP shows the remaining time but does not extend it in v1.
- Requests denied because AAOP was not running have no approval row. They are still visible after restart: the denied tool call appears in the provider's structured output, which the tailer ingests from the log file.
- Verified contract on 2.1.353 (`docs/provider-notes/claude-code.md`): the tool receives `{tool_name, input, tool_use_id}` and must return one text content block whose text is `{"behavior":"allow"}` (optionally with `updatedInput`) or `{"behavior":"deny","message":...}`, with no `structuredContent`. Cover it with a contract test pinned to the tested version.
- Launch with `MCP_TOOL_TIMEOUT` set above the approval timeout so Claude Code keeps waiting for a slow decision (75 s verified; >10 min still to verify before M4 ships).
- Read-only tool calls that Claude Code auto-approves never reach the bridge.
- Tools already allowed by the task's static allow list never reach the bridge.

#### Claude Code external observation (opt-in)

A later adapter feature may install project-local observer command hooks in Claude Code settings. The implementation uses an AAOP-owned hook helper (the app binary in hook mode, ADR-019) rather than embedding an authentication token in a project settings file. Current Claude Code documentation describes lifecycle/tool hook events and supports command hooks for `SessionStart`; handler-type support varies by event. For observer-only hooks:

- Use command hooks through the AAOP-owned hook helper (ADR-019), in exec form (`command` + `args`, no shell). The helper reads the provider's JSON stdin payload and forwards it to the local runtime over the Unix socket; it needs no credential because the socket is user-private.
- Use only event types and hook handler types explicitly supported by the detected Claude Code version. For example, the current Hooks Reference documents `SessionStart` as supporting command and MCP-tool hooks, not HTTP hooks; do not configure an HTTP handler for it.
- Never install a policy hook that blocks tool execution unless the user explicitly enables a policy feature. Observer hooks must return quickly and make no allow/deny decision.
- Set a short timeout and configure non-blocking failure behavior where the provider version supports it. Verify the failure semantics for each event type; do not assume all hook events have identical behavior.
- The helper forwards events to the local IPC receiver over the `0600` Unix domain socket (ADR-016). No token is written to any settings file.
- **Dedupe with managed sessions:** project-local hooks also fire inside AAOP-managed sessions running in that project's worktrees. When a hook event's session ID equals the `provider_session_id` of a managed session (AAOP pre-assigns it with `--session-id`), attach the event to that managed session with `source = hook`; never create a second, observed session for it.
- Make installation opt-in and show the exact settings diff before applying.
- Preserve existing user/project settings; merge only AAOP-owned entries.
- Provide an uninstall action that removes only AAOP-owned hook entries.
- If the app is unavailable, telemetry failure must not prevent Claude Code from doing its work.

Do not claim that an externally started session can be paused, stopped or resumed through AAOP. Hook telemetry is observation, not process ownership.

### 7.6 Codex adapter (Phase 2)

Evaluate two documented integration surfaces:

1. `codex exec --json` / resume commands for scripted execution and JSONL output.
2. `codex app-server` over local stdio JSON-RPC for richer client integration, thread/turn history, approval requests and streamed agent events.

For an embedded product integration, prefer the app-server stdio transport if the installed version exposes the required methods. Do not use the WebSocket transport as a production dependency while the provider documentation labels it experimental/unsupported. Generate or validate protocol schemas against the locally installed Codex version; do not hardcode unversioned assumptions.

App-server protocol evolution must be isolated inside `CodexAdapter`. Include an adapter contract test against at least one pinned Codex CLI version before enabling the provider in the UI.

### 7.7 Gemini CLI adapter (Phase 2/3)

Evaluate documented headless mode with `--output-format stream-json` and its hook system. The documentation exposes JSONL events such as session initialization, messages, tool use/results, errors and final result, as well as session resume/list capabilities in the CLI reference.

Gemini CLI hook configuration uses command hooks with JSON input/output. If external-session telemetry is implemented, reuse the AAOP-owned hook helper (ADR-019) to read stdin JSON and forward a normalized event to the local runtime. Do not assume Gemini hooks support the same HTTP hook type as Claude Code.

### 7.8 Provider capability matrix (initial planning)

This is a planning baseline, not a guarantee for every installed version. Probe and test the actual CLI.

| Capability | Claude Code | Codex | Gemini CLI |
|---|---|---|---|
| Managed non-interactive launch | Documented CLI print mode | Documented `codex exec`; app-server for rich client | Documented headless prompt mode |
| Structured streaming | `stream-json` output | `--json` JSONL or app-server notifications | `stream-json` output |
| Resume | CLI resume options; probe exact version | `codex exec resume` / app-server thread resume | CLI resume by session id |
| Tool lifecycle telemetry | Hooks and structured stream, depending on mode | App-server item/turn events; JSONL | Structured stream and hooks |
| Approval interaction | Permission prompt tool via AAOP MCP bridge (§7.5.1); probe exact version | App-server approval requests | Provider-specific; probe support |
| External session observation | Command hooks via the AAOP hook helper (ADR-019) | App-server/session inventory approach to evaluate | Command hooks; helper integration required |
| External process control | Not assumed | Not assumed | Not assumed |

### 7.9 Capability-aware UI

Every action button must check the session's capability snapshot.

Examples:

- Show `Stop` only for an owned process or provider control API that supports stop.
- Show `Resume` only when a valid provider session ID and documented resume support are available.
- Show `Send instruction` only when a running-session input channel is supported.
- Show `Observed only` for external sessions with telemetry but no control.

Do not display non-functional buttons.

---

## 8. Process Supervision and Event Ingestion

### 8.1 Process launch model

A process launch request includes:

```rust
pub struct ProcessLaunchSpec {
    pub executable: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub env_overrides: HashMap<OsString, OsString>,
    pub clear_env: bool,
    pub stdin_mode: StdinMode,          // Null for managed provider sessions
    pub stdout_file: PathBuf,           // per-session log file, opened for append
    pub stderr_file: PathBuf,
    pub new_process_group: bool,        // true for managed provider sessions
}
```

Rules:

- Do not invoke `/bin/sh -c`, `cmd.exe /C`, PowerShell `-Command` or equivalent for provider launch.
- Use a direct process spawn with explicit argv.
- Keep the existing user environment unless there is a documented reason to clear it; do not log environment values.
- Do not pass secrets on the command line.
- Never render full environment variables in logs or UI.
- Resolve executable paths safely. GUI apps may receive a different PATH than an interactive terminal; support user-selected executable path and show the detected path.
- Set the working directory explicitly: the task worktree for code tasks, otherwise the project root.
- **Detached spawn (ADR-015):** redirect stdout/stderr to the per-session files (`Stdio::from(File)`), stdin to null, and start a new process group (`CommandExt::process_group(0)` on Unix). No shell is involved. The provider must not depend on a pipe held by AAOP.
- Persist the session row (status `starting`, session UUID, log paths) **before** spawning, then record PID, process group ID and process start time immediately after.

### 8.2 Stream handling

For every managed process:

- The tailer follows the stdout and stderr files independently, from the persisted offsets.
- Only complete newline-terminated lines are parsed; a trailing partial line is held until more data arrives or the session is final.
- Parse provider stdout according to adapter mode; stderr is never fed to the JSON parser.
- Persist normalized events to SQLite and advance `stdout_offset`/`stderr_offset` in the same transaction, so a crash between them cannot lose or duplicate an event.
- Determine the end of a session from the provider's final structured `result` event plus process liveness; record the exit status when the OS exposes it, otherwise leave `exit_code` null and say why.
- Handle invalid JSON lines as diagnostic text/unknown provider output; do not crash the supervisor.
- Apply backpressure: UI rendering must not block file consumption. Because output lands on disk first, a slow consumer cannot stall the provider.

### 8.3 Event pipeline

```mermaid
flowchart LR
  LOGS[Session log files] --> TAIL[Tailer: complete lines only]
  TAIL --> PARSE[Provider parser]
  HELPERS[Permission bridge / hook helper] --> SOCK[Unix socket receiver]
  SOCK --> VAL[IPC message validator]
  PARSE --> NORM[Normalized AgentEvent]
  VAL --> NORM
  NORM --> TX

  subgraph TX[One DB transaction]
    DEDUPE[Dedupe by provider id / dedupe_key / request_id]
    APPEND[Append immutable event]
    PROJ[Update session/task projection]
    OFF[Advance stdout/stderr offset - log sources only]
    DEDUPE --> APPEND --> PROJ --> OFF
  end

  TX -- after commit --> BUS[Internal event bus]
  BUS --> UI[Tauri frontend event]
```

Event ingestion must be idempotent where provider event IDs or stable dedupe keys exist. When no provider event ID exists, use a session-scoped fingerprint based on event type, provider timestamp, payload fragment and sequence position. Do not deduplicate merely by text because two identical tool calls may legitimately occur.

### 8.4 Timestamp rules

- Store UTC timestamps in RFC 3339 / ISO 8601 format.
- Preserve provider time (`occurred_at`) separately from ingestion time (`received_at`).
- If provider time is missing or malformed, leave it null and use `received_at` for display ordering.

### 8.5 Log strategy

- SQLite stores event summaries, metadata and references.
- Full stdout/stderr and optional raw JSON event files live under the application-data directory.
- Use per-session files.
- **Never rotate, truncate or move the log file of a running session**: the detached provider holds it open and AAOP's offsets point into it. Rotate, compress or delete only after the session is final and fully ingested.
- Warn in the UI when a running session's log exceeds a configurable size (default 200 MB); offer interrupting the session, not truncating the file.
- Default retention should be configurable. Never delete logs from an active session.
- Provide an export action for diagnostics.

### 8.6 Application event names

Use stable namespaced frontend event topics, for example:

- `aaop://session-updated`
- `aaop://agent-event`
- `aaop://task-updated`
- `aaop://verification-updated`
- `aaop://provider-health-updated`

Payloads must be versioned and typed. Do not expose raw internal structs without a stable serialization boundary.

---

## 9. Persistence Design

### 9.1 Database configuration

- SQLite database in Tauri application-data directory.
- Enable foreign keys.
- Enable WAL mode.
- Set a reasonable busy timeout.
- Use transactions for state projection + event insertion.
- Use schema migrations checked into source control.
- Use prepared/parameterized queries only.

### 9.2 Initial schema (conceptual SQL)

The implementation may normalize/rename columns as needed, but must preserve the entities and constraints.

```sql
CREATE TABLE projects (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  root_path TEXT NOT NULL UNIQUE,
  display_path TEXT NOT NULL,
  git_remote_url TEXT,
  default_branch TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  archived_at TEXT
);

CREATE TABLE provider_installations (
  id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  executable_path TEXT NOT NULL,
  version TEXT,
  availability TEXT NOT NULL,
  capabilities_json TEXT NOT NULL,
  last_probed_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(provider, executable_path)
);

CREATE TABLE tasks (
  id TEXT PRIMARY KEY,
  project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
  title TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  objective TEXT NOT NULL,
  constraints_json TEXT NOT NULL DEFAULT '[]',
  acceptance_criteria_json TEXT NOT NULL DEFAULT '[]',
  delivery_requirements_json TEXT NOT NULL DEFAULT '[]',
  requirements_version INTEGER NOT NULL DEFAULT 1,
  status TEXT NOT NULL,
  phase TEXT NOT NULL DEFAULT 'unknown',
  priority TEXT NOT NULL DEFAULT 'normal',
  budget_max_attempts INTEGER,
  budget_max_duration_seconds INTEGER,
  budget_max_cost_usd REAL,
  base_ref TEXT,
  branch_name TEXT,
  worktree_path TEXT,
  permission_policy_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  started_at TEXT,
  completed_at TEXT
);

CREATE TABLE agent_sessions (
  id TEXT PRIMARY KEY,
  provider_installation_id TEXT REFERENCES provider_installations(id) ON DELETE SET NULL,
  provider TEXT NOT NULL,
  provider_session_id TEXT,
  project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
  origin TEXT NOT NULL,
  control_mode TEXT NOT NULL,
  status TEXT NOT NULL,
  status_reason TEXT,
  executable_path_snapshot TEXT,
  working_directory TEXT,
  process_id INTEGER,
  process_group_id INTEGER,
  process_started_at TEXT,
  stdout_offset INTEGER NOT NULL DEFAULT 0,
  stderr_offset INTEGER NOT NULL DEFAULT 0,
  permission_bridge TEXT NOT NULL DEFAULT 'none',
  started_at TEXT,
  last_activity_at TEXT,
  ended_at TEXT,
  exit_code INTEGER,
  model_name TEXT,
  usage_json TEXT,
  capabilities_snapshot_json TEXT NOT NULL,
  stdout_log_path TEXT,
  stderr_log_path TEXT,
  transcript_path TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX idx_sessions_status ON agent_sessions(status);
CREATE INDEX idx_sessions_project ON agent_sessions(project_id);
CREATE INDEX idx_sessions_provider_session ON agent_sessions(provider, provider_session_id);

CREATE TABLE task_sessions (
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
  role TEXT NOT NULL DEFAULT 'primary',
  linked_at TEXT NOT NULL,
  linked_by TEXT NOT NULL DEFAULT 'user',
  PRIMARY KEY(task_id, session_id)
);

CREATE TABLE agent_events (
  id TEXT PRIMARY KEY,
  session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL,
  task_id TEXT REFERENCES tasks(id) ON DELETE SET NULL,
  provider TEXT NOT NULL,
  provider_event_id TEXT,
  event_type TEXT NOT NULL,
  source TEXT NOT NULL,
  occurred_at TEXT,
  received_at TEXT NOT NULL,
  sequence_no INTEGER,
  summary TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  raw_payload_ref TEXT,
  dedupe_key TEXT UNIQUE
);

CREATE INDEX idx_agent_events_session_time ON agent_events(session_id, received_at);
CREATE INDEX idx_agent_events_task_time ON agent_events(task_id, received_at);
CREATE INDEX idx_agent_events_type ON agent_events(event_type);

CREATE TABLE task_events (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  event_type TEXT NOT NULL,
  occurred_at TEXT NOT NULL,
  payload_json TEXT NOT NULL
);

CREATE TABLE artifacts (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL,
  kind TEXT NOT NULL,
  name TEXT NOT NULL,
  uri_or_path TEXT NOT NULL,
  version_fingerprint TEXT,
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL
);

CREATE TABLE project_worktree_setup (
  project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
  copy_files_json TEXT NOT NULL DEFAULT '[]',      -- relative paths inside project root
  setup_commands_json TEXT NOT NULL DEFAULT '[]',  -- [{executable, argv}]
  timeout_seconds INTEGER NOT NULL DEFAULT 900,     -- per command
  updated_at TEXT NOT NULL
);

CREATE TABLE project_verification_commands (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  executable TEXT NOT NULL,
  argv_json TEXT NOT NULL DEFAULT '[]',
  relative_cwd TEXT NOT NULL DEFAULT '.',
  timeout_seconds INTEGER NOT NULL DEFAULT 600,
  required INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(project_id, name)
);

CREATE TABLE verification_runs (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
  command_id TEXT REFERENCES project_verification_commands(id) ON DELETE SET NULL,
  command_name TEXT NOT NULL,
  argv_json TEXT NOT NULL,
  working_directory TEXT NOT NULL,
  artifact_fingerprint TEXT,
  artifact_fingerprint_after TEXT,
  status TEXT NOT NULL,
  exit_code INTEGER,
  stdout_log_path TEXT,
  stderr_log_path TEXT,
  started_at TEXT,
  ended_at TEXT,
  summary TEXT
);

CREATE TABLE approvals (
  id TEXT PRIMARY KEY,
  task_id TEXT REFERENCES tasks(id) ON DELETE CASCADE, -- null for unassigned sessions
  session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL,
  request_id TEXT UNIQUE, -- provider tool_use_id; makes re-sent permission requests idempotent
  operation_type TEXT NOT NULL,
  operation_payload_json TEXT NOT NULL,
  artifact_fingerprint TEXT,
  evidence_refs_json TEXT NOT NULL DEFAULT '[]',
  risk_level TEXT NOT NULL,
  status TEXT NOT NULL,
  requested_at TEXT NOT NULL,
  timeout_at TEXT,
  decided_at TEXT,
  decision_source TEXT,
  decision_note TEXT,
  CHECK (task_id IS NOT NULL OR session_id IS NOT NULL)
);

CREATE INDEX idx_approvals_pending ON approvals(status, session_id);

CREATE TABLE checkpoints (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  version INTEGER NOT NULL,
  phase TEXT NOT NULL,
  confirmed_json TEXT NOT NULL DEFAULT '[]',
  rejected_hypotheses_json TEXT NOT NULL DEFAULT '[]', -- each entry: {text, source: app|agent|user, ...}
  next_steps_json TEXT NOT NULL DEFAULT '[]',
  unverified_json TEXT NOT NULL DEFAULT '[]',
  artifact_refs_json TEXT NOT NULL DEFAULT '[]',
  contract_version INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE(task_id, version)
);
```

A `user_settings` key/value table may be added in the initial implementation.

**As implemented in Milestone 1** (`apps/desktop/src-tauri/migrations/0001_init.sql`), the schema adds:

- `projects.is_git`;
- `tasks.status_reason` (holds the note for `accepted_manual`);
- `tasks.attempts_used` (every move to `queued` counts as one launch against `budget_max_attempts`);
- `user_settings`;
- CHECK constraints on every enum column;
- `CHECK (operation_type <> 'provider_tool_permission' OR session_id IS NOT NULL)` on `approvals`;
- a unique partial index allowing at most one `primary` row per task in `task_sessions`;
- triggers that reject UPDATE and DELETE on `agent_events` and `task_events`. Because of these triggers, deleting a task or session that has events is refused. Archive instead (§9.3).

Migrations are applied in order using `PRAGMA user_version`. A database newer than the app is refused.

`verification_runs` keeps a snapshot of `command_name`/`argv_json` so history stays correct after a preset is edited or deleted.

### 9.3 SQLite rules

- Never store large raw logs as giant JSON strings in `agent_events`.
- Never write the full database from the UI.
- Use repository interfaces and migrations.
- Use foreign keys and indexes for session/task timeline queries.
- Preserve event rows even when a provider session is deleted/archived; deletion policy should prefer soft archive.
- Treat malformed/unknown provider payload as data to diagnose, not a reason to corrupt the DB.

---

## 10. Task Contract and Context Model

### 10.1 Minimal task contract shape

```json
{
  "objective": "Implement the requested feature in the selected repository.",
  "constraints": [
    "Do not change public APIs unless required and explicitly approved.",
    "Do not modify unrelated files.",
    "Do not commit or push without approval."
  ],
  "acceptanceCriteria": [
    {
      "id": "AC-1",
      "description": "The requested behavior is implemented.",
      "verification": "manual_or_command"
    },
    {
      "id": "AC-2",
      "description": "Relevant tests pass.",
      "verification": "command"
    }
  ],
  "deliveryRequirements": [
    "Summarize changed files.",
    "List checks run and their outcomes.",
    "List unresolved limitations."
  ]
}
```

### 10.2 Task creation UI

Required:

- Title.
- Project/workspace (optional only if the task is not codebase-specific).
- Objective.

Optional but recommended:

- Constraints.
- Acceptance criteria.
- Delivery requirements.
- Budget limits.
- Preferred provider/model.

The user must be able to create a task before filling all optional fields. Validation must distinguish draft completeness from launch readiness.

### 10.3 Context assembly

For MVP, construct provider prompt from:

1. Objective.
2. Constraints.
3. Acceptance criteria.
4. Delivery requirements.
5. Project root and any explicitly selected files/instructions.
6. Current task checkpoint if resuming a task with a new provider session.
7. A short closing instruction asking the agent to end its run with a fenced `aaop_checkpoint` JSON block (confirmed facts, rejected hypotheses, next steps, open questions). See §5.12 for how it is used.

Do not automatically send all prior events or all project files into every prompt. Provide concise relevant context and explicit artifact references.

### 10.4 Requirements vs hypotheses

Store confirmed facts/rejected hypotheses/next steps in checkpoint records. These do not mutate the task contract. If the provider suggests changing an acceptance criterion, present it as a proposed contract change requiring explicit user approval.

---

## 11. Verification Design

### 11.1 Verification is separate from agent final response

The provider's final response is an output, not proof of completion.

Task success requires either:

- all required automated acceptance checks pass; or
- the user explicitly marks an item as manually accepted, with the action audited.

If there are no acceptance criteria/verification commands, the outcome should be `completed_unverified` or equivalent—not silently `succeeded`.

### 11.2 Verification command configuration

A project may define reusable command presets such as:

- `tests`: executable `pnpm`, args `["test"]`.
- `typecheck`: executable `pnpm`, args `["typecheck"]`.
- `lint`: executable `pnpm`, args `["lint"]`.

The schema must store executable and argv separately. Never concatenate a user-configured command into a shell string.

### 11.3 Execution safety

- Require an explicit working directory: the task worktree for tasks with a worktree, otherwise the project root.
- Validate that the canonical working directory is inside the selected project root or the task's AAOP-managed worktree, unless the user explicitly approves another directory.
- Show the exact executable and arguments before running a new command preset.
- Provide timeout and cancellation.
- Capture stdout/stderr separately.
- Record exit code and environment failures distinctly.
- No implicit `sudo`, administrator elevation or privilege escalation.
- No automatic production deployment/release actions in MVP.

### 11.4 Artifact binding

Before verification, calculate a fingerprint for the artifact under test:

- If Git repo (computed inside the task worktree):
  - `HEAD` commit SHA;
  - hash of `git diff --binary HEAD` (staged + unstaged changes to tracked files);
  - the sorted list of untracked, non-ignored files (`git ls-files --others --exclude-standard -z`) with a content hash of each. Files above a size limit (default 5 MB) are hashed by size + mtime and flagged as such.
  - Fingerprint = hash of the three parts above; keep the parts in metadata for diagnostics.
- If no Git: deterministic hash of relevant files may be used; avoid reading huge/unbounded directories.
- Generated files (caches and OS/editor litter such as `__pycache__/`, `node_modules/`, `.pytest_cache/`, `.DS_Store`) are not part of the artifact in either case (ADR-023), so a check that only writes caches is still evidence.

Capture the fingerprint **before** the verification command runs and **again after** it exits. If they differ (the command itself changed files, such as a formatter or snapshot update), record status `mutated_artifact`: the run is kept as history but is not valid evidence for either fingerprint.

Store the fingerprint on `VerificationRun`. If files change afterward, display the previous verification as stale.

### 11.5 Review rubric (future extension)

A separate reviewer agent may later evaluate acceptance criteria, but it must receive the exact artifact fingerprint and evidence. A second model does not automatically make verification independent. Critical checks should remain deterministic or externally controlled where practical.

---

## 12. Recovery and Reconciliation

### 12.1 Startup recovery

On application startup:

1. Query all sessions previously marked `starting`, `running`, `waiting_for_input`, `waiting_for_approval` or `interrupting`.
2. For managed sessions, verify whether the process identity still matches. Do not trust PID alone; compare recorded start time and process group if available.
   - **Still alive:** resume tailing stdout/stderr from the persisted offsets; the session continues normally. Pending approvals whose `timeout_at` has passed are marked expired (the helper has already denied them).
   - **Gone:** ingest the remainder of the log files from the offsets first. If a final provider `result` event is found, apply it as the outcome. Only if no final event exists, continue with step 3.
3. If the process is gone without a final event, check provider resume support and the provider session ID.
4. If provider state can be queried, reconcile against the provider's actual state.
5. If actual state cannot be established, mark `unknown` and explain why.
6. Append `recovery.reconciled` event with prior belief, observed state, evidence and selected action.
7. Never automatically relaunch a task that may already have completed an external side effect.

### 12.2 Process termination

For a managed process:

- Send signals to the recorded process group (not to a single PID), after re-checking process identity (PID + start time).
- First request graceful termination using the provider/OS method available.
- Wait a bounded grace period.
- If still alive, offer/perform force termination according to explicit user action or configured shutdown policy.
- Record whether termination was graceful or forced.
- Do not use process-name matching to kill arbitrary provider instances.

### 12.3 Resume behavior

A resume request must include:

- AAOP session ID.
- Provider session/thread ID if available.
- Project working directory.
- Provider executable/version.
- Resume capability confirmation.
- Optional follow-up prompt.

If the provider cannot resume, show that clearly and allow the user to start a new session using the task checkpoint. Do not pretend that a new session is a continuation of the old context.

### 12.4 Unknown external side effects

For future operations such as creating a PR, pushing a branch or publishing an artifact, track operation state as planned/submitted/confirmed/outcome_unknown. On a timeout after submission, query the external service using a stable identifier before retrying. Idempotency keys should be used when the external API supports them.

---

## 13. UI / UX Specification

### 13.0 Design source

Status: **provisionally approved (2026-12-21)**. The user reviews the design again against the implementation; feedback then updates the artifacts and this section.

- Design system (tokens, components, usage rules): https://claude.ai/artifact/A86rGZ5bH3PVr4DwNmV6aV
- App screens (Overview, Approvals, Tasks, Session detail, Create task, Project settings, first run and system states): https://claude.ai/artifact/ARJUWy99vbdQQL5ugRCUXR

Decisions:

- Minimal, dense, Linear-like style. Dark theme first; light theme is complete, not an afterthought.
- Colour is reserved for status, and each status colour has one fixed meaning:
  - blue: running;
  - amber: needs the user's decision now (pending approval) and nothing else;
  - orange: needs attention (blocked, stalled);
  - red: failed;
  - teal: succeeded with verification evidence (kept off the red/green axis);
  - violet with a dashed ring: completed but unverified;
  - grey: unknown, cancelled and other neutral states.
- `completed_unverified` and `unknown` never look like success; every status also has an icon and a text label, never colour alone.
- Fonts: Geist for UI, Geist Mono for logs, IDs, paths and commands. Bundle them with the app; do not load them from a CDN at runtime.
- Text contrast meets WCAG AA in both themes.
- No logo yet; a lettermark is a placeholder.

### 13.1 Navigation

Primary sidebar:

1. Overview
2. Approvals (shows the pending count)
3. Projects
4. Tasks
5. Agent Sessions
6. Activity
7. Settings

Keep navigation compact. Do not add separate navigation sections for every backend concept in v1.

Each section reopens on the screen it was left on (`lastBySection` in the app store); choosing the section already open returns to its list. New task is not remembered.

### 13.2 Overview dashboard

Show:

- Active sessions count.
- Pending tool-permission approvals, first and most prominent, each with tool, input summary, task and time remaining before auto-deny.
- Sessions waiting for user input.
- Failed/stalled sessions.
- Active tasks and their task status.
- Recent activity timeline.
- Provider health/installation status.
- Usage/cost summary only when provider data is available; label estimated/provider-reported values.

Dashboard cards must be clickable and filter the corresponding list.

### 13.3 Projects screen

- Add project through native directory picker.
- List order: pinned projects first (`projects.pinned_at`, newest pin on top, at most three), then by last activity (latest `tasks.updated_at` or session activity), then by name. Columns: pin, name (Not Git chip), folder, last activity, tasks with the active count.
- Show root path and Git detection.
- Show provider availability for this project.
- Show tasks, worktrees and sessions associated with the project.
- Project settings live on their own screen (Settings on the project header, back to the project): worktree setup, verification command presets, opt-in Claude Code observation hooks, and approval rules with automatic approval (ADR-025).

### 13.4 Tasks screen

List columns:

- Title.
- Project.
- Status.
- Phase.
- Active session/provider.
- Updated time.

Task details should have tabs/sections:

- Overview/contract.
- Sessions.
- Activity.
- Artifacts.
- Verification.
- Checkpoints.

Make the contract visible while the task is running.

### 13.5 Sessions screen

List columns:

- Provider.
- Session title/first prompt summary.
- Project.
- Linked task.
- Status.
- Origin (managed/observed).
- Model (if known).
- Last activity.
- Duration.

Session detail:

- Status and capability-aware controls.
- Live event timeline.
- stdout/stderr log viewer.
- Tool activity when exposed.
- Usage metrics where exposed.
- Process/provider identifiers in a diagnostics section.

### 13.6 Activity timeline

- Chronological event stream.
- Filter by project, task, session, provider and event type.
- Group repeated streaming text deltas to avoid UI overload.
- Keep raw event details behind a disclosure panel.
- Show timestamps and event source (provider/app/verification/recovery).

### 13.7 Status language

Use clear user-facing labels:

- Running
- Waiting for input
- Waiting for approval
- Idle
- Interrupting
- Interrupted
- Completed
- Failed
- Unknown

Avoid displaying `unknown` as a success state. Include concise reason text when available.

### 13.8 Empty states

- No provider installed: explain how to install/select provider executable.
- No project: show add-project action.
- No tasks: show create-task action.
- No sessions: show launch-session action.
- Provider integration unavailable: show probe details and capability limitations.

### 13.9 UI quality requirements

- Dark and light theme support.
- Responsive layout for desktop window resizing.
- Keyboard accessibility for primary operations.
- Long logs must be virtualized; do not render every log line in the DOM at once.
- Loading, empty, error and stale states are mandatory.
- Confirmation dialogs for destructive actions.

---

## 14. Tauri Command and Event API

Keep command names typed and narrow. Exact names may follow the codebase conventions, but these use cases must exist.

### 14.1 Provider commands

- `provider_list_installations()`
- `provider_detect_installations()`
- `provider_probe(installation_id)`
- `provider_get_capabilities(installation_id)`

### 14.2 Project commands

- `project_add(path)`
- `project_list()`
- `project_get(project_id)`
- `project_update(project_id, patch)`
- `project_archive(project_id)`
- `project_get_git_status(project_id)`

### 14.3 Task commands

- `task_create(input)`
- `task_list(filters)`
- `task_get(task_id)`
- `task_update_contract(task_id, contract_patch)`
- `task_set_status(task_id, requested_transition)`
- `task_get_timeline(task_id, cursor, limit)`
- `task_create_checkpoint(task_id, checkpoint_input)`
- `task_get_checkpoints(task_id)`

### 14.4 Session commands

- `session_launch(input)`
- `session_list(filters)`
- `session_get(session_id)`
- `session_interrupt(session_id)`
- `session_resume(input)`
- `session_get_events(session_id, cursor, limit)`
- `session_events_page(session_id, filter, offset, limit)`: one timeline page, newest first, with the total that matches the filter (`all`, `all_with_hooks`, `tools`, `messages`, `app`, `hooks`)
- `session_get_logs(session_id, stream, offset, limit)`
- `session_get_capabilities(session_id)`

### 14.5 Verification commands

- `verification_list_presets(project_id)`
- `verification_create_preset(input)`
- `verification_run(input)`
- `verification_cancel(run_id)`
- `verification_get(run_id)`

### 14.5a Approval and worktree commands

- `approval_list(filters)`
- `approval_page(filters, offset, limit)` → `{ items, total }`: the Approvals screen's decided requests, 20 per page; `filters.decisionSources` picks out `auto`
- Approval rules (ADR-025):
  - `approval_rules_list(project_id?)`, `approval_rule_add(project_id?, kind, pattern, note)`, `approval_rule_delete(id)`;
  - `project_approval_auto(project_id)`, `project_set_approval_auto(project_id, off|rules|low)`;
  - `approval_rule_test(project_id?, command)` → the analysis and whether it would be allowed automatically, without running anything. The verdict lists each part (`parts`: text, outcome `asked` / `allowed_by_rule` / `builtin_safe` / `risky` / `not_covered`, the deciding rule or risk, the part's own `riskLevel`, and a `suggestion`: a pattern that covers the part, or none when AAOP never allows it automatically). Parts also carry `opaque` / `opaqueReason`: AAOP cannot tell everything the part runs, and only an exact allow rule covers it (ADR-026); its `suggestion` is then the exact command.
  - `approval_rule_preview(approval_id, candidates[{kind, pattern, allProjects}])` → `{projectId, projectName, mode, verdict, blockingAsk}`: the request read against its project's rules plus the candidates, which are not stored; `blockingAsk` lists the stored always-ask rules it matches. Backs Add rule… on an approval card; rules are then added with `approval_rule_add`.
  - Listed approvals carry `matchedRules`, and their analysis includes Always ask matches.
- Every listed approval carries `analysis` (`domain/command_analysis.rs`), read from the input when listed:
  - the agent's own `description`;
  - what the call does;
  - its risks, with a level for each.
  - Bash is split into simple commands. Here-document bodies are not commands. Cleanup of temporary files and of files the same call created is not a risk.
  - The analysis is a guide, not a boundary: every request still needs a decision. The card folds long input to its first lines, and the exact input is one click away.
- `approval_decide(approval_id, decision, scope, note)` — `scope`: `this_call | rest_of_session`
- `task_get_worktree(task_id)`
- `task_remove_worktree(task_id, force)` — requires confirmation; refuses uncommitted changes unless `force`

### 14.5b Plan commands (ADR-022)

- `plan_create(input)`, `plan_list()`, `plan_get(plan_id)`: `input.documents` are file paths anywhere on disk and `input.brief` is a description; at least one is required. Both are committed to `docs/plan/` on the plan branch when the plan is created.
- `project_create(parent_dir, name)`: a new folder with an empty Git repository, added as a project
- `plan_start_drafting(plan_id)`: read-only planning agent (Claude Code), which also starts the plan over; `plan_save_steps(plan_id, outline)`: while a draft
- `plan_discuss(plan_id, message)`: the next turn of the planning conversation. It carries the current outline; a reply with a plan block replaces the draft. `plan_get` returns the discussion as `messages`
- `plan_approve(plan_id)`: creates one task per step that has none (the branch and worktree exist from `plan_create`)
- `plan_start_clarify(plan_id)`, `plan_answer_questions(plan_id, answers, finish)`, `plan_skip_clarify(plan_id)`, `plan_save_requirements(plan_id, text)`: the interview before planning (ADR-029); the plan is `drafting` while the interviewer runs, and `plan_get` returns it as `clarify`
- `plan_reopen(plan_id, feedback)`: a done plan starts a new round; the planning agent proposes new milestones after the finished ones, which stay locked. `plan_discard_reopen(plan_id)`: drops them; the plan is done again (ADR-028)
- `plan_merge_step(step_id)`, `plan_resolve_conflict(step_id)`, `plan_skip_step(step_id)`
- `plan_approve_milestone(plan_id)`, `plan_set_paused(plan_id, paused)`, `plan_cancel(plan_id)`
- `plan_update_settings(plan_id, settings)`: steps at a time (1–8), automatic retries per step (0–10, default 3), reviewer on/off, accept unchecked steps the reviewer approved (default on), merge automatically (default off, ADR-024) and final review by the user (default on: the last open milestone always waits for the user, ADR-028). Allowed until the plan ends; applies from the next reconcile, and running steps are not stopped
- Event `aaop://plan-updated` `{ schemaVersion, planId }`

### 14.6 Settings/diagnostics commands

- `settings_get()`
- `settings_update(patch)`
- `diagnostics_export(input)`
- `app_get_runtime_status()`

### 14.7 API response envelope

Use a stable typed result, for example:

```ts
export type ApiResult<T> =
  | { ok: true; data: T }
  | {
      ok: false;
      error: {
        code: string;
        message: string;
        details?: unknown;
        retryable?: boolean;
      };
    };
```

Rust/Tauri serialization may use an equivalent typed `Result`; the frontend must receive consistent error codes.

### 14.8 Event payload contract

```ts
export interface AgentEventDto {
  schemaVersion: 1;
  id: string;
  sessionId?: string;
  taskId?: string;
  provider: "claude_code" | "codex" | "gemini_cli" | "system";
  eventType: string;
  source: "stdout" | "stderr" | "hook" | "app" | "provider_api" | "recovery" | "verification";
  occurredAt?: string;
  receivedAt: string;
  sequenceNo?: number;
  summary: string;
  payload: Record<string, unknown>;
}
```

Do not rely on TypeScript types alone for runtime validation. Validate external provider JSON in Rust before constructing the DTO.

---

## 15. Security, Privacy and Reliability

### 15.1 Local-first privacy

- Default behavior sends no AAOP telemetry to a cloud service.
- Do not upload prompts, source code, logs or usage to AAOP-owned servers.
- Provider CLIs may communicate with their own provider services under the user's existing account; AAOP must not misrepresent this as offline execution.
- Add a clear local data location and export/delete controls.

### 15.2 Process security

- No arbitrary shell execution API.
- Direct executable + argv only.
- Resolve and validate executable path.
- Do not place credentials in args.
- Do not log environment variable values.
- Limit inherited environment where practical without breaking the provider's documented authentication/session behavior.
- Validate working directory against the selected project root.
- Do not automatically run elevated commands.

### 15.3 Tauri security

- Keep Tauri capabilities minimal.
- Do not grant the WebView broad filesystem or shell permissions.
- Implement process launch and filesystem operations in Rust commands with validation.
- Use a restrictive Content Security Policy.
- Do not expose a generic shell plugin to arbitrary frontend input.
- If sidecars are later used, explicitly scope allowed binaries and arguments in Tauri capabilities.

### 15.4 Secrets

- Prefer OS credential manager/keychain for any AAOP-owned integration secret.
- Do not copy Claude/Codex/Gemini API keys into AAOP settings.
- Redact common secret patterns from logs where possible.
- Do not display auth configuration files or their contents.

### 15.5 Local helper IPC security (permission bridge and hooks)

- Hook and permission helpers talk to AAOP only over the Unix domain socket in app-data, created with mode `0600` inside a `0700` directory (ADR-016). No TCP listener.
- The receiver verifies the peer UID equals the current user (`SO_PEERCRED` / `getpeereid`).
- Reject unknown project/session association and oversized messages.
- Rate-limit ingestion per local session.
- The permission bridge is fail-closed; observation hooks are fail-open.
- Hook telemetry endpoint is not an arbitrary command endpoint.
- Use observer-only hooks by default; no policy interception by default.
- Hook failure must not break provider execution.
- Settings file modifications must be reversible and preserve unrelated settings.

### 15.6 Data retention

- Provide retention controls for raw log files.
- Keep event metadata longer than verbose logs if user chooses.
- Deleting/archiving a project must not unexpectedly delete its task history.
- Avoid destructive cleanup of provider-owned session data.

### 15.7 Reliability requirements

- No unbounded memory accumulation from stdout streams.
- No UI render loop caused by token-by-token events.
- Database write errors are surfaced and logged; they must not be silently ignored.
- Provider crash, malformed JSON and unexpected exit must not crash AAOP.
- App restart must not mark an uncertain session successful.
- Every process start attempt must produce a persistent session record before the provider is spawned.

---

## 16. Performance and Operational Requirements

Initial targets (validate during implementation):

| Area | Target |
|---|---|
| Cold start | Dashboard usable within 3 seconds on a typical developer laptop (excluding first migration/OS delays) |
| Live event display | 95% of received provider events visible within 500 ms under normal local load |
| Event persistence | Event is persisted before/at UI notification; UI must not be the only event store |
| UI responsiveness | Scrolling a large timeline must remain responsive with virtualized rows |
| Memory | No unbounded growth with long-running sessions; logs written incrementally to disk |
| Recovery | Startup reconciliation completes without blocking dashboard indefinitely; show recovery in progress |
| Database | No lost confirmed event after a committed transaction |

Do not claim precise global cost analytics until all integrated providers expose comparable data. Display provider-reported usage separately from estimated cost.

---

## 17. Testing Strategy

### 17.1 Test layers

**Domain unit tests**

- Task state transition validity.
- Session state transition validity.
- Contract validation.
- Capability-based action availability.
- Verification freshness after artifact changes.
- Retry budget and stop conditions.

**Provider adapter tests**

- Version probe parsing.
- Command argument construction.
- JSONL parser fixtures.
- Unknown event handling.
- Malformed JSON handling.
- Session ID extraction.
- Usage extraction only when present.
- Provider exit-code mapping.

**Process supervisor integration tests**

- Start fake child process.
- Read stdout/stderr concurrently.
- Persist events while process is running.
- Graceful interrupt and forced termination.
- Non-zero exit code.
- Child process crash.
- App/service cancellation behavior.
- Large output without memory blow-up.
- Detached process keeps running after the supervisor is dropped; a new supervisor re-attaches from saved offsets with no lost or duplicated events.
- Partial last line in a log file is not parsed until completed.
- Interrupt signals the whole process group.

**Permission bridge tests**

- Approve, deny and timeout round-trips through a fake MCP client.
- Socket unavailable ⇒ deny.
- Peer with a different UID is rejected.

**Worktree tests**

- Two tasks on one fixture repo get separate worktrees and branches.
- Remove refuses a worktree with uncommitted changes unless forced.

**Persistence tests**

- Migrations from empty database.
- Foreign key constraints.
- Event insert + projection update transaction.
- Dedupe behavior.
- Checkpoint optimistic concurrency.
- Recovery from incomplete session rows.

**Verification tests**

- Passing command.
- Failing command.
- Environment failure (executable missing, dependency service unavailable).
- Timeout.
- Cancellation.
- Stale artifact fingerprint invalidates a prior pass.
- Adding an untracked file changes the fingerprint.
- A command that rewrites files yields `mutated_artifact`.

**Frontend tests**

- Dashboard state rendering.
- Capability-aware controls.
- Live event updates.
- Error/empty/loading states.
- Long timeline virtualization.

**End-to-end tests**

- Add project -> create task -> launch provider -> receive event -> inspect logs -> interrupt/complete -> run verification -> persist task result -> restart app -> recover view.

### 17.2 Fake provider executable

Create a deterministic test executable or test harness that can:

- Emit known JSONL events.
- Emit malformed lines.
- Delay output.
- Write stderr.
- Exit with configurable codes.
- Hang until interrupted.
- Call the permission prompt tool and wait for a decision.
- Keep writing output after its parent process exits.
- Emit duplicate and out-of-order events.

This allows the runtime to be tested without requiring a paid provider account.

### 17.3 Live provider smoke test

A separate optional smoke test may use the installed Claude Code CLI and user authentication. It must never run destructive tasks by default. It should use a temporary fixture repository and a harmless read-only prompt.

### 17.4 Definition of done

A feature is not done because the UI compiles. It must include tests for the domain/process/persistence behavior it introduces and a visible error state for failure cases.

---

## 18. Repository Structure

Use a monorepo with a clear frontend/backend boundary. Proposed structure:

```text
autonomous-agent-operations-platform/
├── README.md
├── TECHNICAL_DESIGN_SOLUTION.md
├── package.json
├── pnpm-workspace.yaml
├── tsconfig.base.json
├── apps/
│   └── desktop/
│       ├── package.json
│       ├── vite.config.ts
│       ├── src/
│       │   ├── app/
│       │   ├── components/
│       │   ├── features/
│       │   │   ├── dashboard/
│       │   │   ├── projects/
│       │   │   ├── tasks/
│       │   │   ├── sessions/
│       │   │   ├── activity/
│       │   │   └── settings/
│       │   ├── hooks/
│       │   ├── lib/
│       │   ├── stores/
│       │   ├── types/
│       │   └── main.tsx
│       └── src-tauri/
│           ├── Cargo.toml
│           ├── tauri.conf.json
│           ├── capabilities/
│           ├── migrations/
│           └── src/
│               ├── main.rs
│               ├── lib.rs
│               ├── commands/
│               ├── application/
│               ├── domain/
│               ├── infrastructure/
│               │   ├── database/
│               │   ├── filesystem/
│               │   ├── process/
│               │   ├── logging/
│               │   └── notifications/
│               ├── providers/
│               │   ├── mod.rs
│               │   ├── claude_code/
│               │   ├── codex/
│               │   └── gemini_cli/
│               ├── verification/
│               ├── recovery/
│               └── events/
├── crates/
│   ├── aaop-ipc/           # Shared socket message types for runtime and helpers
│   ├── aaop-permission-mcp/# MCP stdio helper for the permission bridge (M4)
│   └── (hook helper)       # the app binary with --aaop-hook (ADR-019, M6)
├── packages/
│   ├── ui/                 # Optional shared UI primitives
│   └── shared-types/       # DTOs/schema shared with frontend
└── docs/
    ├── adr/
    ├── provider-notes/
    └── testing/
```

Do not create empty packages solely to match the tree. Use the smallest structure that keeps UI, domain logic, process management and provider-specific code separated.

---

## 19. Implementation Milestones

Implement one milestone at a time. Keep the application runnable after every milestone.

After Milestone 9, work follows `docs/roadmap/next-phase.md` (read its *Baseline corrections* first).

### Milestone 0 — Repository and technical validation

Tasks:

1. Inspect the existing repository before changing files.
2. Confirm current project conventions and avoid replacing working infrastructure unnecessarily.
3. Scaffold Tauri 2 + React + TypeScript only if no suitable app exists.
4. Confirm the app can build and launch on macOS.
5. Add strict TypeScript/lint/format/test tooling.
6. Add Rust formatting/lint/test commands.
7. Add this TDS to the repository.
8. Verify that Claude Code CLI exists and capture the installed version, but do not assume the version or flags.
9. Spike (throwaway, documented in `docs/provider-notes/claude-code.md`):
   - `claude -p --output-format stream-json --verbose --session-id <uuid>` with stdout/stderr redirected to files and stdin null, in a new process group; confirm the process keeps running after the parent exits.
   - `--permission-prompt-tool` with a minimal MCP stdio server: confirm the flag works on the installed version (it is not listed in `--help` for 2.1.353) and record the exact request/response JSON shape from the official docs.
   - `--resume <session-id>` on a finished session.
   - `git worktree add` / `remove` on a fixture repository.

Acceptance criteria:

- Desktop window launches.
- Frontend and Rust tests/build commands are documented.
- Spike results are recorded, including any flag that does not behave as this TDS assumes. If `--permission-prompt-tool` is not usable, stop and revise ADR-014 before Milestone 4.
- No provider logic or mocked success path is required yet.

### Milestone 1 — Domain model and SQLite foundation

Tasks:

1. Implement domain enums and DTOs for Project, Task, AgentSession, AgentEvent, Artifact, VerificationRun, Approval, Checkpoint and ProviderInstallation.
2. Implement state transition validation (including `waiting_for_approval`, `accepted_manual` and the manual-retry rules in §6.1).
3. Create SQLite database (rusqlite) and migrations.
4. Implement repositories and transaction boundaries, including "events + log offset" in one transaction.
5. Add unit/integration tests for migrations, state transitions and transaction behavior.
6. Add seed/demo data only behind a development-only flag; never mix mock sessions with real sessions in production UI.

Acceptance criteria:

- A project and task can be created/listed/retrieved.
- Task/session states reject invalid transitions.
- Agent events are append-only.
- Projection update + event insertion + offset update are atomic.

### Milestone 2 — Claude Code managed execution (detached)

Tasks:

1. Implement provider registry and capability model.
2. Detect Claude Code executable path and version; probe flags.
3. Build a Claude Code adapter behind the provider trait.
4. Persist the session row, then launch a real provider process **detached** (ADR-015): pre-assigned `--session-id`, stdout/stderr to files, stdin null, new process group.
5. Implement the log tailer with persisted offsets.
6. Parse structured stream events and map known event types.
7. Preserve unknown events and parser diagnostics.
8. Capture result, exit status and usage only when available.
9. Implement interrupt by process group and confirm the process is gone.
10. Permissions: static policy only in this milestone (`--permission-prompts none` + task permission mode + allow/deny lists).
11. Minimal restart behavior: on app start, re-attach the tailer to still-running sessions from their offsets.
12. Add fake-provider and adapter fixture tests (including a fake that keeps writing after the parent exits).

Acceptance criteria:

- User can start one real Claude Code session from the UI.
- Events appear in the UI in near real time.
- Quitting AAOP while a session runs does not stop the session; reopening AAOP shows all events written meanwhile, with no gaps or duplicates.
- Interrupt works and is reflected only after the process is confirmed gone.
- Malformed provider output does not crash the app.

### Milestone 3 — Operational UI and per-task worktrees

Tasks:

1. Implement dashboard summary queries.
2. Implement project list/detail.
3. Implement task create/detail and contract display, including permission policy.
4. Implement the worktree manager (ADR-013): create a worktree + branch on first launch of a task in a Git project; apply the project's worktree setup preset (copy files, setup commands); show branch/worktree and setup log in task detail; confirm-before-remove action. Include a settings screen for the worktree setup preset.
5. Implement session list/detail and capability-aware actions.
6. Implement event timeline with filters and log viewer.
7. Add live Tauri event subscriptions.
8. Add explicit managed/unassigned session labeling.

Acceptance criteria:

- Task and session remain distinct entities.
- One task can have multiple sessions linked over time; only the primary session drives task status.
- Session without task is supported.
- Two tasks in the same repository run at the same time without touching each other's files.
- A non-Git project allows at most one active session at a time, and the UI says why.
- A worktree setup preset (for example copy `.env`, run `pnpm install`) runs before the agent starts; a failing setup command leaves the task `blocked` with the setup log visible, and the agent is not launched.
- The task's diff artifact shows all changes, including new untracked files, without AAOP creating any commit.
- UI never offers an unsupported action.
- Status and event changes update without manual refresh.

### Milestone 4 — Permission bridge and approval UI

Tasks:

1. Implement the local IPC receiver on a `0600` Unix socket with peer-UID check (ADR-016).
2. Implement the `aaop-permission-mcp` helper (MCP stdio server exposing the prompt tool) with reconnect and fail-closed timeout.
3. Write the per-session `--mcp-config` file and launch with `--permission-prompts host --permission-prompt-tool mcp__aaop__approve`.
4. Create approval records, drive `waiting_for_approval`, show exact tool + input, deliver decisions.
5. Notification (OS notification and dashboard badge) when an approval is pending.
6. Contract tests for the prompt-tool JSON shape pinned to the tested CLI version.

Acceptance criteria:

- A tool call needing permission appears in the AAOP UI; approve and deny both reach the running agent.
- With AAOP closed, permission requests are denied (not hung), and are visible as `app_unavailable`/expired after restart.
- Timeout produces a recorded deny.
- Tools allowed by the static allow list never reach the bridge.

### Milestone 5 — Verification and task completion semantics

Tasks:

1. Implement project verification presets.
2. Run configured executable + argv in the task worktree (or validated project directory).
3. Capture stdout/stderr, timeout and exit code.
4. Implement artifact fingerprinting (HEAD + diff + untracked files, §11.4), before and after each run.
5. Bind verification to artifact fingerprint; detect `mutated_artifact`.
6. Implement task result evaluation and the `running → verifying / completed_unverified` trigger.
7. Implement `accepted_manual` with required note.

Acceptance criteria:

- Passing verification is attached to the exact artifact fingerprint.
- Changing the working diff **or adding an untracked file** makes the previous verification stale.
- A verification command that modifies files is recorded as `mutated_artifact`, not as a pass.
- Environment failure is distinct from test failure.
- Task cannot be marked verified based only on provider final text.

### Milestone 6 — Claude Code external observation (opt-in)

Moved ahead of full recovery: most developers run Claude Code interactively, so observing those sessions delivers value early. It reuses the local IPC receiver from Milestone 4.

Tasks:

1. Implement the hook helper (the app binary with `--aaop-hook`, ADR-019) forwarding hook JSON over the Unix socket.
2. Add size/rate limits for observation messages.
3. Install Claude Code observer command hooks into a project-local settings file only after explicit user consent, showing the exact diff.
4. Merge settings without overwriting unrelated content.
5. Use observer-only events and non-blocking failure behavior.
6. Display observed sessions as `observe_only`; merge hook events from AAOP-managed sessions into the managed session by `provider_session_id`.
7. Implement uninstall/repair integration actions.
8. Test settings preservation and app-unavailable behavior.

Acceptance criteria:

- A Claude Code session launched outside AAOP can be observed when instrumentation is installed and AAOP is running.
- Hook delivery does not block coding work when AAOP is unavailable.
- AAOP never claims control of an externally started process.
- Uninstall removes only AAOP-owned settings.

### Milestone 7 — Recovery, checkpoints and resume

Tasks:

1. Implement checkpoint creation/versioning from the three sources in §5.12 (app-derived, agent-reported `aaop_checkpoint` block, user edits).
2. Implement full startup reconciliation (§12.1), building on the M2 re-attach.
3. Verify process identity (PID + start time + process group) before treating a session as active.
4. Represent uncertain state as `unknown`.
5. Implement follow-up via `--resume` and start-new-session-from-checkpoint flow.
6. Implement stall suggestions (§6.1).
7. Add fault-injection tests: AAOP killed mid-session, provider killed mid-session, log file with a partial last line, pending approval during restart.

Acceptance criteria:

- Relaunching AAOP reconstructs task/session history.
- Unknown session state is never shown as completed.
- Resume uses provider-native session continuity only when confirmed.
- A new session started from a checkpoint receives the checkpoint, not the previous transcript.
- No automatic duplicate side effects occur during recovery.

### Milestone 8 — Codex and Gemini providers

Tasks:

1. Validate current Codex CLI/app-server behavior with a pinned version.
2. Implement Codex adapter and JSON-RPC/JSONL parsing behind the provider trait.
3. Validate app-server method/schema compatibility at runtime or startup.
4. Implement Gemini CLI stream-json adapter.
5. Add Gemini session resume/list where confirmed by installed CLI.
6. Re-evaluate ADR-015 per provider: a stdio JSON-RPC integration (Codex app-server) cannot be detached the same way; document the trade-off.
7. Add adapter fixture tests and live smoke tests.

Acceptance criteria:

- Same normalized session/task UI works for each provider.
- Provider-specific gaps are displayed honestly.
- Unknown events are retained.
- One provider upgrade does not require domain/UI rewrites.

### Milestone 9 — Multi-agent orchestration (future, not part of MVP)

Only begin after real usage shows a need for coordinated parallel work beyond independent per-task worktrees.

Potential scope:

- Task decomposition into graph nodes.
- Dependency DAG.
- Worker assignment.
- Targeted retry of failed nodes.
- Reviewer/QA agents.
- Merge/approval gates.

Every new orchestration component must solve a demonstrated failure and have measurable acceptance tests.

Status: M9.1 and M9.2 done after the MVP, at a semi-automatic level (ADR-022).
- **M9.1:**
  - plans, outlines proposed by a planning agent and approved by the user;
  - dependency order and parallel steps;
  - plan branch with snapshot commits;
  - merge gate, conflict handling, milestone gate;
  - orchestrator that survives restarts.
- **M9.2:**
  - reviewer agent;
  - automatic retries within a budget;
  - verification of the plan branch at milestone gates.
- Added later: opt-in automatic merging into the plan branch (ADR-024) and a read-only graph view of a plan (ADR-032).
- Still deferred:
  - editing the plan graph (next roadmap step);
  - agent-to-agent messaging.

---

## 20. Global Acceptance Criteria for v1

The v1 release candidate is acceptable only when all of the following are true:

1. A developer can add a local project.
2. A developer can create a task contract.
3. AAOP can detect a Claude Code CLI installation and report its version/status.
4. AAOP can launch a real Claude Code session from the selected project.
5. Provider stdout/stderr are captured without deadlocks.
6. Structured provider output is parsed into normalized events.
7. Events and session state are persisted locally.
8. Sessions and tasks are separate first-class records.
9. The UI displays live sessions, activity and logs.
10. AAOP can interrupt a managed session and confirm its process exit.
11. A developer can run verification commands using safe executable/argv configuration.
12. Verification results are tied to an artifact fingerprint that includes untracked files.
13. Task status distinguishes success, failure, blocked, stalled, budget exhaustion, cancellation, unverified completion and manual acceptance.
14. App restart restores task/session history and reconciles uncertain sessions.
15. No session is shown as successfully completed based only on silence or a provider's unverified final message.
16. No arbitrary shell command API is exposed to the frontend.
17. Malformed provider events, process crashes and database errors are handled without corrupting existing data.
18. Tests cover the domain state machines, event persistence, process supervision and at least one end-to-end workflow.
19. Two tasks in the same Git repository can run in parallel without modifying each other's files.
20. A provider permission request is shown in the AAOP UI and the user's decision reaches the running agent; with AAOP closed, it is denied rather than left hanging.
21. Quitting or crashing AAOP while a session runs does not stop the session, and on restart all events written meanwhile are ingested without gaps or duplicates.

---

## 21. Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Provider protocols change | Adapter breaks or drops events | Isolate adapters; version probes; fixture tests; preserve unknown events |
| Provider emits incomplete telemetry | UI shows incomplete activity | Display source/capability limitations; do not infer missing events |
| Process ownership confusion | AAOP might kill the wrong process | Store process identity; control only recorded process groups; never kill by process name |
| PID reuse after restart | Wrong process may be identified | Verify start time/identity and provider session ID; otherwise mark unknown |
| High-volume token/event stream | UI and SQLite overload | Batch deltas; summarize; virtualize UI; bounded queues; retain raw logs separately |
| Hook receiver unavailable | Observed events are missed | Observer hooks are non-blocking; show telemetry gap; reconcile if possible |
| Existing settings overwritten | User loses provider configuration | Explicit opt-in; structured merge; backup; uninstall only AAOP-owned entries |
| Cost estimates inaccurate | Misleading spend dashboard | Label provider-reported vs estimated; hide unavailable metrics |
| Scope expands into agent framework | Slow delivery and unclear product | Keep multi-agent graph orchestration out of MVP |
| Verification becomes coupled to executor | False confidence | Bind evidence to artifact fingerprint; deterministic checks outside agent control |
| `--permission-prompt-tool` is hidden from `--help` and may change or be removed | Approval UI stops working | M0 spike; contract test pinned to the tested version; fall back to static policy (`permission_bridge = static`) and show the limitation |
| Orphaned detached sessions (AAOP uninstalled or never reopened) | Agents keep running unseen and spending | Show running count in tray; "stop all" on quit is one click; budgets enforced by duration where possible; document how to list AAOP sessions from a terminal |
| Worktrees consume disk and accumulate | Disk usage grows; stale branches | Show worktree size per task; cleanup suggestions for finished tasks; never delete without confirmation |
| Per-session log grows unbounded while running | Disk exhaustion | Size warning threshold; offer interrupt; rotate only after the session ends |
| Agent-reported checkpoint content is wrong | New session builds on false "facts" | Store with `source = agent`, show as unverified, require user promotion to confirmed |

---

## 22. Coding-Agent Instructions for Claude Code

When implementing this document, follow these operating rules:

1. **Inspect before editing.** First inspect the repository, package manager, current structure, build scripts and existing code. Do not replace an existing working app just to match the proposed folder tree.
2. **Create an implementation plan.** Convert the milestones into small issues/tasks with explicit acceptance criteria.
3. **Work milestone by milestone.** Do not start multi-agent orchestration or later-phase provider integrations before the earlier milestone is complete and tested.
4. **Keep the app runnable.** Each milestone must compile and have a basic smoke test.
5. **Do not fake provider integration.** Use a fake provider only in automated tests or an explicitly labelled demo mode. The real UI must distinguish mock from real sessions.
6. **No undocumented assumptions.** Before implementing a provider feature, inspect the current official provider documentation and the locally installed version. Record any version-specific behavior in `docs/provider-notes/`.
7. **No arbitrary shell execution.** Process execution must use executable + argv + cwd; never interpolate task text into a shell command.
8. **No secrets in logs.** Never print environment values, API keys, auth files or tokens.
9. **Preserve unknown events.** If an event is not recognized, persist an `unknown.provider_event` diagnostic with the provider event name and safe payload reference.
10. **No false success.** A provider final message alone does not prove task acceptance. Keep verification outcome separate.
11. **Test failure paths.** Include timeout, cancellation, malformed JSON, provider crash, DB error and recovery tests for relevant changes.
12. **Summarize each milestone.** Report changed files, architecture decisions, tests run, tests not run, remaining limitations and next milestone.
13. **Update this document when decisions change.** Any departure from an ADR must be recorded in a short ADR under `docs/adr/` and reflected here.
14. **Do not implement every idea at once.** The goal is a small, complete, dependable operations product—not a large agent framework.

### 22.1 Recommended first prompt to Claude Code

Use this prompt after placing the TDS in the repository root:

```text
Read TECHNICAL_DESIGN_SOLUTION.md completely before making changes.

First inspect the existing repository and report:
1. Current project structure and stack.
2. Existing build/test/lint commands.
3. Any code or infrastructure that can be reused.
4. Conflicts between the existing repository and the TDS.
5. The smallest implementation plan for Milestone 0 and Milestone 1.

Do not implement later milestones yet. Do not replace working infrastructure without explaining why. Do not make assumptions about provider capabilities; verify against current official documentation and the installed CLI version. Keep the app runnable and include tests.

After inspection, implement Milestone 0 only. Report files changed, commands run, test results and any blockers. Wait for explicit approval before proceeding to Milestone 1.
```

---

## 23. Official Technical References

Provider and desktop integration details can change. Re-check these sources at implementation time and record the tested CLI version/protocol schema.

### Claude Code

- [Claude Code Hooks Reference](https://code.claude.com/docs/en/hooks) — lifecycle events, command/HTTP hooks, JSON payloads and failure behavior.
- [Claude Code CLI Reference](https://code.claude.com/docs/en/cli-reference) — CLI flags, executable behavior and session controls.
- [Run Claude Code programmatically](https://code.claude.com/docs/en/headless) — non-interactive execution and structured output modes.

### OpenAI Codex

- [Codex App Server](https://learn.chatgpt.com/docs/app-server) — bidirectional JSON-RPC integration, thread/turn lifecycle and approvals.
- [Codex CLI Reference](https://learn.chatgpt.com/docs/cli/reference) — `codex exec`, JSONL output and resume commands.

### Gemini CLI

- [Gemini CLI Headless Mode](https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/headless.md) — JSON and stream-JSON output.
- [Gemini CLI Hooks Reference](https://github.com/google-gemini/gemini-cli/blob/main/docs/hooks/reference.md) — hook schemas and lifecycle.
- [Gemini CLI Configuration Reference](https://github.com/google-gemini/gemini-cli/blob/main/docs/reference/configuration.md) — CLI configuration and output format.

### Tauri

- [Tauri 2 Architecture](https://v2.tauri.app/concept/architecture/) — process model and security boundary.
- [Tauri 2 Security](https://v2.tauri.app/security/) — capabilities and permissions.
- [Tauri External Binaries / Sidecars](https://v2.tauri.app/develop/sidecar/) — only relevant if a helper binary is needed for provider hooks or background runtime.

---

## 24. Final Product and Engineering Guardrail

AAOP must not become a dashboard that only shows process status, and it must not become an oversized autonomous-agent framework before the core operations workflow is proven.

The product's core value is the reliability layer around existing coding agents:

- **Observe:** know what is happening and preserve the evidence.
- **Control:** act only where the provider and process ownership permit it.
- **Coordinate:** associate work with tasks and dependencies without forcing a multi-agent framework into the MVP.
- **Recover:** reconcile state after interruption instead of blindly retrying.
- **Verify:** tie acceptance to evidence and the exact artifact version.

The operational standard is:

> When a run succeeds, the developer can see why its result is acceptable. When it fails, the developer can identify what remains unresolved. When it resumes, the system can continue from durable state without asking the developer to reconstruct the entire history.
