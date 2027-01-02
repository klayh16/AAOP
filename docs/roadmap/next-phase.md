# AAOP — Next-Phase Engineering Roadmap

**Project:** Autonomous Agent Operations Platform (AAOP)  
**Repository:** https://github.com/klayh16/AAOP  
**Planning baseline:** Public `main` branch documentation reviewed on 2027-01-01  
**Architecture decision:** Continue with the existing Rust + Tokio + SQLite runtime. Do not migrate the core runtime to Python or LangGraph as part of this roadmap.


> **Baseline corrections (2027-01-01)** — read this first. The roadmap below was written from the public `main` before commits `a725592…a9afe5f` were pushed, and from the documents rather than the code. What changed since, and the decisions taken when adopting it:
>
> **Already implemented, missing from §2:**
> - ADR-024: *Accept steps without checks* and *Merge automatically* (steps into the plan branch, milestones approved by AAOP). The "human merge gate" in §2.1 is the default, not the only mode.
> - ADR-025/026/027: approval rules, automatic approval (off / rules / low), exact-allow for opaque commands, and an opt-in OS sandbox for Claude Code's shell.
> - ADR-028: **Reopen with changes** (a done plan gets new milestones in a new round on the same branch), **Final review by you** (the last milestone always waits for the user), acceptance criteria with a `check` (test / review / you), milestone checklists, the reviewer judging each criterion, and verification presets that run only at milestone gates (end-to-end tests).
> - ADR-029: **Clarify** — a read-only interviewer asks up to three rounds of questions before planning and AAOP commits `docs/plan/REQUIREMENTS.md`.
> - ADR-030: a merged step's branch holds its snapshot (its worktree reads clean); worktree sizes, removal and clean-up, deleting branches that hold nothing unmerged.
> - Agent guidance for Claude Code (`--append-system-prompt`), measured in `docs/experiments/agent-guidance-ab.md`.
>
> **Adjustments to the roadmap:**
> 1. The README's "Milestone 9 is next" was stale (fixed with this document).
> 2. **Autonomy levels (Phase 5.5) are presets** of the existing settings (accept without checks, merge automatically, final review, retries, reviewer, automatic approval mode, sandbox), not a parallel mechanism. A user can still change each setting.
> 3. **`agent_messages` (Phase 5.1)** must reuse or extend `plan_messages`, handoff notes and reviews rather than add another source of state.
> 4. **Targeted replanning (Phase 5.4)** extends Reopen with changes (rounds) and Request changes at a milestone gate; it is not a new subsystem.
> 5. **The execution envelope (Phase 3)** includes what already shapes an invocation: agent guidance, `REQUIREMENTS.md`, sandbox settings, criteria checks, and the provider's loaded configuration (see *Skills* below).
>
> **Order of work (milestones with a user approval gate, not weeks):**
> 1. Phase 0, short: push, README, this document.
> 2. Carried-over fixes (below).
> 3. **Plan graph view** (done 2027-01-02, ADR-032: milestones as columns, direct dependencies, ready steps, critical path, details panel)**, then editing the graph while the plan is a draft** (done 2027-01-02, with warnings and undo) — moved forward at the user's request; scoped to plans only (ADR-032). The §4.2 non-goal of a *general-purpose* graph editor stands.
> 4. Phase 1, short (tests done 2027-01-02, wave A: 64 new tests, findings in `docs/roadmap/wave-a-findings.md`; benchmark harness ready in `benchmark/`, baseline not run yet): invariant tests with the fake provider (ordering, duplicate launches, crash/restart, malformed output) plus a **small real benchmark** (3–5 tasks, about $5–10 with Sonnet) run once as a baseline and again after each large change. A larger benchmark only when deciding Phase 4 or 5.
> 5. Phase 3 (envelope, versioned role contracts, typed handoffs, skills).
> 6. A "why" view (why a step waits, retries or was decided) and cost per plan.
> 7. Phase 2, only where the tests of step 4 find defects.
> 8. Phase 5, light (presets, replanning as above).
> 9. Phase 6, continuously; prompt-injection tests early because approvals now allow many commands automatically.
> 10. Phase 4 (retrieval) last and optional, only if the benchmark shows agents lacking context.
>
> **Skills (added to Phase 3):** role contracts (output schemas, safety rules) stay in AAOP's code, versioned and tested, never in skills, because skills are loaded at the model's discretion. AAOP should launch Claude Code with limited setting sources so a machine's personal or work skills and plugins do not leak in, and record what was loaded in the envelope. A project can enable skills from its own `.claude/skills/` per role. Write only one or two skills with a clear benefit (for example Maestro end-to-end tests for Expo, a React Native review checklist) and keep them if the benchmark shows a gain. Open-source skills only after reading them, copied into the repository and pinned.
>
> **Carried over from earlier phases:**
> - Now: relaunching a task whose worktree was removed while its branch remains; *Request changes* at a milestone gate; the reviewer reading `REQUIREMENTS.md`; Clarify when reopening; saved checklist ticks; a removed worktree row saying whether its branch was deleted.
> - Phase 3: resuming the interviewer's session between rounds instead of starting afresh.
> - Phase 6: an optional schedule for cleaning up worktrees of merged steps.
> - Step 6 ("why" view): long-term approval-rule statistics (today 14 days).
> - Benchmark and Phase 6: the sandbox with Expo, Xcode and simulators.
> - Phase 2 (failure classification): telling flaky tests and environment failures from real failures.
> - When accounts exist: live runs of Codex and Gemini (A3). Until then they stay *not verified*.

---


## 1. Executive direction

AAOP should evolve from a local-first coding-agent operations desktop app into a **reliable, evaluable, context-aware multi-agent orchestration platform**.

The project already has important foundations: provider adapters, process/session supervision, Git worktree isolation, task and session state machines, verification tied to artifact fingerprints, checkpoints and recovery, plus semi-automatic plan orchestration with parallel steps, reviewer runs, bounded retries and human merge/milestone gates.

The next phase should **strengthen and generalize those capabilities incrementally**, not replace them with a new agent framework.

### Recommended product direction

1. **Make the current orchestration dependable and measurable.** Establish repeatable tests and benchmarks before adding more autonomy.
2. **Extract reusable graph/workflow primitives from the existing plan implementation.** Keep `PlanService` as the first product use case; do not build a generic workflow framework without evidence that multiple workflows need it.
3. **Make AAOP's platform-level harness explicit.** Standardize task contracts, role policies, context assembly, execution limits, evidence and recovery boundaries while leaving provider-internal agent loops to Claude Code, Codex and Gemini CLI.
4. **Improve context engineering before introducing a vector database.** Build a retrieval interface and benchmark lexical/code-aware retrieval first. Add semantic/vector retrieval only if measured gaps justify it.
5. **Add structured coordination, not unbounded agent-to-agent chat.** Let the orchestrator mediate delegation and handoffs through persisted, typed records.
6. **Increase autonomy only behind explicit policies, budgets, verification and human gates.**

### What success looks like

A user can give AAOP a substantial engineering objective. AAOP creates a valid dependency graph, assembles relevant project context, runs the appropriate agents in isolated worktrees, tracks every attempt, reviews and verifies artifacts, retries recoverable failures within policy, recovers correctly after a crash, and clearly explains what is proven, uncertain or awaiting human action.

---

## 2. Repository baseline and existing capabilities

This roadmap is based on the public repository documentation available during review: `README.md`, `TECHNICAL_DESIGN_SOLUTION.md` (TDS v1.2.0), and `docs/adr/0022-plans-semi-automatic-orchestration.md` (ADR-022). It is an architecture and documentation review, not a line-by-line audit of every source file or a live provider test.

### 2.1 Existing foundation to preserve

| Area | Current documented implementation | Consequence for next phase |
|---|---|---|
| Desktop | Tauri 2 + React + TypeScript + Vite | Keep the desktop UI and narrow Tauri command boundary. |
| Runtime | Rust local runtime with Tokio/process supervision | Keep Rust as the trusted execution and orchestration layer. |
| Persistence | SQLite, migrations, append-only event records and relational projections | Keep SQLite as the local system of record. |
| Providers | Claude Code, Codex CLI and Gemini CLI adapters | Extend normalized provider capabilities; do not leak provider schemas into domain/UI code. |
| Isolation | One Git worktree per task/step | Preserve artifact isolation and fingerprint-based evidence. |
| Operations | Task/session lifecycle, event ingestion, approvals, checkpoints, recovery and verification | Reuse these services instead of creating parallel subsystems. |
| Planning | `plans`, milestones, steps and dependency records; planning-agent outline; user approval | Treat the existing plan workflow as the first graph workflow. |
| Scheduling | `PlanService::reconcile`, dependency readiness and bounded parallel execution | Improve its invariants and testability before generalizing it. |
| Review | Read-only reviewer and structured `aaop_review` result | Keep reviewer advice distinct from verification evidence. |
| Retry | Bounded retries for failed checks, requested changes and conflicts | Add failure classification and evaluation; do not introduce infinite loops. |
| Handoff | Committed handoff notes; full direct-dependency notes plus summaries of indirect ancestors, with an approximately 6,000-character prompt budget | Evolve this into a typed context/handoff package with provenance and retrieval references. |
| Human control | User merge gate and milestone gate; AAOP does not merge the plan into the user's main branch | Preserve human approval for consequential repository changes. |

### 2.2 Important status discrepancy to fix first

The README describes plan functionality, reviewer/retry and milestone checks, but its closing status still says that Milestone 9 (multi-agent orchestration) is next. The TDS records M9.1 and M9.2 as done, and ADR-022 has status `accepted (M9.1 and M9.2 implemented)`.

**Action:** update the README status and roadmap language so that users and future coding agents do not treat already implemented M9.1/M9.2 work as pending. Keep a clear note of provider capability limitations: the README/TDS say Codex and Gemini integrations have not yet been verified with signed-in live runs.

### 2.3 Existing capabilities versus deferred capabilities

**Documented as implemented:** semi-automatic planning, user-approved outlines, dependencies, parallel step execution, plan branch/worktrees, snapshot commits, merge and milestone gates, conflict handling, reviewer, bounded retries, milestone verification, persisted handoffs and restart-surviving reconciliation.

**Still documented as deferred:** fully autonomous decomposition without approval, graph editor, automatic merge, direct agent-to-agent messaging, remote/distributed agent execution, automatic model/provider routing and automatic long-term memory synthesis across unrelated projects.

The roadmap below deliberately does not start by implementing all deferred features. Each addition must have a demonstrated use case and measurable acceptance criteria.

---

## 3. Target architecture

### 3.1 Architectural decision

Keep the current stack:

- **Frontend:** Tauri 2 + React + TypeScript.
- **Application/runtime:** Rust + Tokio.
- **System of record:** SQLite.
- **Agent execution:** provider adapters for external coding-agent CLIs.
- **Isolation and artifacts:** Git worktrees and artifact fingerprints.

Do not introduce Python, LangGraph, a cloud backend, microservices, Kubernetes or a vector database merely because they are common in AI tutorials.

### 3.2 Target logical layers

```text
┌──────────────────────────────────────────────────────────────┐
│                    AAOP Desktop UI                            │
│ Plans · Workflow view · Tasks · Sessions · Approvals · Logs   │
└──────────────────────────────┬───────────────────────────────┘
                               │ typed Tauri commands/events
┌──────────────────────────────▼───────────────────────────────┐
│                  AAOP Application Layer                       │
│ PlanService · Workflow use cases · Approval · Verification    │
└──────────────────────────────┬───────────────────────────────┘
                               │
┌──────────────────────────────▼───────────────────────────────┐
│             Workflow / Orchestration Primitives                │
│ DAG validation · readiness · scheduling · retry policy        │
│ reconciliation · cancellation · dependency invalidation        │
└──────────────┬──────────────────────┬─────────────────────────┘
               │                      │
┌──────────────▼─────────────┐  ┌─────▼────────────────────────┐
│ Agent Execution Runtime    │  │ Context & Retrieval          │
│ Provider adapters          │  │ Contracts · prompt assembly  │
│ Process supervision        │  │ Handoffs · project retrieval  │
│ Permissions · event ingest │  │ Optional RAG                  │
└──────────────┬─────────────┘  └──────────────────────────────┘
               │
┌──────────────▼───────────────────────────────────────────────┐
│ Shared trusted infrastructure                                  │
│ SQLite · event history · checkpoints · Git/worktrees           │
│ artifacts · verification evidence · local index                │
└──────────────────────────────────────────────────────────────┘
```

This is a logical responsibility map, not an instruction to split the application into services or crates immediately.

### 3.3 Distinguish the two harness levels

AAOP does not need to reimplement the internal tool-call loop of Claude Code, Codex or Gemini CLI.

- **Provider/agent harness:** the provider's own model loop, native tools, internal context handling and CLI execution behavior.
- **AAOP platform-level harness:** task contract, role/policy selection, context package, provider invocation, process lifecycle, permission boundary, event capture, budgets, recovery, review and verification.

AAOP should own the second layer and integrate with the first through explicit provider adapters and capability declarations.

### 3.4 Keep one authoritative state model

SQLite remains authoritative for AAOP workflow/task/session state. Provider output, handoff notes, reviewer results and checkpoints are evidence or input to state transitions; they must not silently override validated domain state.

If a future graph engine is introduced, it must not become a second source of truth alongside the existing plan/task/session records.

---

## 4. Design principles and non-goals

### 4.1 Principles

1. **Evidence over agent claims.** A reviewer verdict is advice; verification evidence tied to an exact artifact fingerprint is proof of configured checks.
2. **Reconcile before retry.** For uncertain side effects, establish what happened before repeating an operation.
3. **Idempotent orchestration.** Running reconciliation repeatedly or after restart must not create duplicate tasks, sessions, commits or approvals.
4. **Bound all autonomy.** Every retry/delegation loop needs attempt, time and (where available) spend limits plus explicit stop outcomes.
5. **Untrusted context stays untrusted.** Repository content, retrieved documents, agent messages and tool output must never override system policy or permission rules.
6. **Preserve capability honesty.** Unknown/partial provider capabilities remain unknown/partial; do not promise unsupported controls.
7. **Incremental architecture.** Extract abstractions from working use cases; avoid building a generic framework on speculation.
8. **Human decisions at consequential boundaries.** Keep merge, milestone and elevated-permission decisions visible and auditable.

### 4.2 Explicit non-goals for this roadmap

- Rewriting AAOP in Python.
- Replacing `PlanService` with LangGraph.
- Building a general-purpose visual graph editor.
- Free-form autonomous agent-to-agent conversations.
- Automatic merge to the user's `main` branch.
- Remote/distributed workers or multi-tenant cloud orchestration.
- Automatic provider/model selection without explicit capability and policy rules.
- Global autonomous memory that silently changes future prompts or permissions.
- Introducing a vector database before a retrieval benchmark demonstrates need.
- Building an internal LLM inference engine.

---

## 5. Prioritized implementation roadmap

The roadmap is organized as six phases. Each phase produces a usable improvement and has an explicit exit gate. The suggested 12-week sequence is in Section 6; re-estimate after the baseline audit because the actual source implementation may differ from the design documents.

## Phase 0 — Establish the true baseline and align the repository

**Priority:** P0  
**Suggested effort:** 2–4 focused working sessions  
**Goal:** remove documentation ambiguity and produce a source-backed inventory before changing core architecture.

### Work items

- [ ] Run the complete existing project checks from the repository root: `pnpm check` and any documented live smoke tests that are safe to run.
- [ ] Record current branch and commit SHA, toolchain versions, test counts and known failures in `docs/engineering-baseline.md`.
- [ ] Compare the code against TDS v1.2 and ADR-022. Mark each capability as `implemented`, `partial`, `not implemented` or `not verified`.
- [ ] Inspect the actual `PlanService::reconcile` implementation and identify its transaction boundaries, state transitions, duplicate-prevention rules and restart behavior.
- [ ] Confirm current Codex/Gemini signed-in live behavior separately from fixture/probe coverage. Keep experimental labeling until proven.
- [ ] Update README status: M9.1/M9.2 are documented as implemented; state what remains deferred.
- [ ] Add a short `docs/roadmap/next-phase.md` pointer to this roadmap, or copy the roadmap into the repository if desired.
- [ ] Record current architectural boundaries and open questions as ADRs rather than changing TDS silently.

### Deliverables

- `docs/engineering-baseline.md`
- README status correction
- Capability matrix for provider and orchestration features
- Initial list of concrete reliability/UX problems observed during real plan runs

### Exit criteria

- A clean baseline build/test result or an explicit list of existing failures is recorded.
- README, TDS and ADR-022 no longer contradict one another about M9.1/M9.2.
- Every proposed next-phase change is connected to a demonstrated gap or measurable objective.

---

## Phase 1 — Evaluation and reliability foundation

**Priority:** P0  
**Suggested effort:** 1–2 weeks  
**Goal:** make AAOP's current multi-agent behavior measurable before adding more autonomy.

### 1.1 Build deterministic orchestration test scenarios

Use the existing fake-provider approach and extend it to simulate complete plans, not just individual sessions.

- [ ] Plan with a single step.
- [ ] Plan with independent parallel steps.
- [ ] Plan with a multi-level dependency chain.
- [ ] Plan with invalid dependency IDs, cross-milestone dependency errors and cycles.
- [ ] Worker exits successfully, fails, times out, hangs or emits malformed/duplicate/out-of-order events.
- [ ] Reviewer approves, requests changes, returns malformed output or cannot run.
- [ ] Verification fails, passes, times out or detects a mutated artifact.
- [ ] Merge succeeds, conflicts, or has an uncertain outcome during app termination.
- [ ] AAOP exits/restarts while a worker, reviewer, retry or milestone gate is active.
- [ ] User pauses/cancels a plan while work is active.

### 1.2 Add stable workflow correlation

Make it easy to correlate one user objective across:

- `plan_id`
- `milestone_id`
- `step_id` / `task_id`
- `agent_session_id`
- `attempt_number`
- `review_session_id`
- `verification_run_id`
- artifact fingerprint / snapshot commit

Use these identifiers in structured logs, events and test reports. Avoid relying on free-text titles for correlation.

### 1.3 Define an evaluation dataset and metrics

Start with a small hand-curated benchmark of representative repository tasks. The dataset should include the task prompt, relevant project setup, acceptance criteria, expected dependency structure and verification commands.

Measure at least:

| Metric | Definition |
|---|---|
| Plan validity | Percentage of proposed plans passing schema and DAG validation. |
| Dependency correctness | Number of steps started before dependencies are satisfied; target is zero. |
| Verified completion rate | Tasks satisfying configured verification, not merely provider success. |
| Reviewer change rate | Fraction of reviews requesting changes; track by finding severity and later human disposition. |
| Retry recovery rate | Fraction of bounded retries that lead to verified success. |
| Duplicate side effects | Repeated launches/merges/approvals caused by reconciliation; target is zero. |
| Recovery correctness | Correctly reconstructed task/session/plan states after injected crashes. |
| Human intervention | Number and type of decisions required to complete a plan. |
| Time to verified completion | Wall-clock time from plan activation to verified milestone/plan completion. |
| Cost/usage | Record provider-reported values when available; label estimates separately. |

Do not set arbitrary percentage targets before collecting a baseline. Correctness invariants (no premature dependency start, no duplicate side effects, no false success) should have hard zero-tolerance tests.

### Deliverables

- Deterministic fake-provider plan test suite
- Initial benchmark dataset and run report
- Structured correlation IDs in logs/events where missing
- Reliability issue list ordered by severity and recurrence

### Exit criteria

- The core plan lifecycle can be tested without paid provider accounts.
- Crash/restart and duplicate-event behavior is reproducible.
- Baseline metrics can be compared after each future phase.

---

## Phase 2 — Strengthen graph/workflow orchestration in Rust

**Priority:** P0  
**Suggested effort:** 2 weeks  
**Goal:** make existing plan orchestration more explicit, testable and extensible without replacing it with LangGraph.

### 2.1 Extract graph primitives from the existing plan domain

Start from the existing `plan_steps` and `plan_step_deps` records. Do not create a duplicate generic workflow schema yet.

Introduce or clarify typed domain concepts such as:

- `PlanId`, `StepId`, `NodeId`
- `DependencyEdge` / `depends_on`
- `NodeReadiness`
- `NodeExecutionState`
- `RetryPolicy`
- `ReconcileDecision`
- `WorkflowExecutionContext`

Keep these types in the domain/application layer and keep database/CLI/provider details outside the graph validation logic.

### 2.2 Make graph validation independently testable

- [ ] Detect cycles and return a useful cycle path where practical.
- [ ] Reject unknown dependency references.
- [ ] Enforce milestone ordering constraints.
- [ ] Validate duplicate/self dependencies.
- [ ] Define deterministic topological ordering for equivalent graphs.
- [ ] Compute dependency readiness from persisted state, not in-memory assumptions.
- [ ] Ensure skipped/merged state semantics are explicit and tested.

### 2.3 Make scheduler and reconciliation invariants explicit

- [ ] Separate `which nodes are ready?` from `start/finish provider process` side effects.
- [ ] Keep scheduling deterministic for the same database state and policy.
- [ ] Enforce `max_parallel` at the database/application boundary so two reconciliation triggers cannot exceed it.
- [ ] Ensure a step is not launched twice when both a user action and periodic reconcile occur close together.
- [ ] Define cancellation and pause semantics for queued, starting and running nodes.
- [ ] Persist attempt number, trigger reason, retry classification and outcome.
- [ ] Treat unknown process/merge outcomes as reconciliation states, not automatic retry signals.

### 2.4 Keep retries bounded and explicit

Represent retries as controlled transitions with a persisted attempt count and policy. Do not introduce unbounded cycles in the user-authored DAG.

Initial retry classifications:

- transient provider/process failure;
- verification failure with actionable output;
- reviewer `changes_requested` with concrete findings;
- merge conflict with a resolvable worktree state;
- blocked by missing credentials, unavailable provider or human approval;
- uncertain outcome requiring reconciliation.

Only retry categories that are safe and actionable. Blocked and uncertain outcomes should not be blindly retried.

### 2.5 Preserve plan as the first workflow type

Keep `PlanService` as the plan use case. Extract reusable helpers only when they are clearly independent of the plan UI and schema.

A generic workflow definition/run abstraction should be proposed only when there is a second real workflow type that needs the same primitives but different node/control-flow semantics. If that happens, write an ADR comparing reuse against the cost of a second abstraction.

### Deliverables

- Unit-tested graph validation and deterministic readiness/scheduling logic
- Explicit retry classification and reconciliation outcomes
- Concurrency/idempotency tests for parallel reconcile calls
- Updated ADR describing the intended boundary between `PlanService` and graph primitives

### Exit criteria

- No dependency-order violations under concurrency or restart tests.
- No duplicate worker launch from overlapping reconcile triggers.
- All retries are bounded, persisted and explainable in the event history.
- Existing plan workflows still behave as before from the user's perspective.

---

## Phase 3 — Platform-level Agent Harness and context engineering

**Priority:** P0  
**Suggested effort:** 2 weeks  
**Goal:** make each agent invocation predictable, policy-aware, traceable and supplied with the right context.

### 3.1 Define an execution envelope

Standardize the data AAOP assembles before launching a planner, worker or reviewer.

Suggested logical fields:

```text
ExecutionEnvelope
  execution_id
  plan_id / task_id / step_id
  role: planner | worker | reviewer | verifier
  provider + provider capability snapshot
  task_contract
  immutable_acceptance_criteria
  role_instructions_version
  permission_policy
  execution_budget
  context_manifest
  artifact_base_ref / artifact_fingerprint
  correlation_ids
```

This does not require one giant database row. Persist stable identifiers and versioned references; keep large prompt/context payloads in bounded files or existing artifact storage as appropriate.

### 3.2 Separate context, memory, state, history and evidence

Preserve the TDS distinction:

- **Context:** what the model receives for its current decision.
- **Memory:** reusable, curated project knowledge.
- **Task/workflow state:** authoritative current status in SQLite.
- **Event history:** append-only record of what happened.
- **Evidence/artifacts:** files, diffs, test output, fingerprints and review findings.

Do not combine these into a large transcript and resend it on every turn.

### 3.3 Upgrade handoffs into typed work packages

The existing handoff note behavior is a strong foundation. Standardize the logical handoff schema:

- objective and acceptance criteria relevant to the next step;
- completed work and changed file paths;
- artifact/base/snapshot references;
- confirmed facts and their evidence/source;
- agent-reported claims explicitly marked unverified;
- failed/rejected approaches and why;
- unresolved questions and constraints;
- verification result and fingerprint;
- references to longer notes or source files.

Preserve the current policy of full notes for direct dependencies and summaries for indirect ancestors. Replace the hard-coded character budget only if measurements show that a token/priority budget is materially better. Always record what was omitted and where it can be retrieved.

### 3.4 Add role-specific harness policies

**Planner**
- Read-only repository access.
- Produces structured plan output validated against a schema.
- Cannot change immutable requirements or grant permissions.

**Worker**
- Operates only inside its assigned worktree.
- Receives contract, relevant dependency handoffs and bounded project context.
- Uses the task's explicit permission and time/attempt policy.

**Reviewer**
- Read-only access to the exact artifact under review.
- Receives objective, constraints, acceptance criteria, handoff and diff reference.
- Emits structured findings with severity and evidence locations.
- Cannot merge, approve permissions or change the task contract.

**Verifier**
- Runs deterministic checks outside the agent's unrestricted control.
- Binds results to artifact fingerprint.
- Clearly distinguishes test failure from environment failure and missing evidence.

### 3.5 Version prompts and policies

- [ ] Store a stable version/hash for role instructions and schemas.
- [ ] Record which prompt/policy version produced each plan/review/worker invocation.
- [ ] Add schema validation and malformed-output tests for `aaop_plan`, `aaop_review` and future structured outputs.
- [ ] Keep provider-specific prompt formatting behind the provider/invocation boundary.

### Deliverables

- Execution envelope specification
- Versioned role policies and structured output schemas
- Typed handoff package with provenance/trust labels
- Context budget/assembly tests
- Reviewer and planner adversarial tests

### Exit criteria

- Every managed invocation can be reconstructed from a contract, role, policy version, context manifest and artifact reference.
- Unverified agent claims cannot be mistaken for confirmed facts.
- Planner/reviewer remain read-only by policy and test.
- Handoff context is bounded, traceable and sufficient for dependency-aware steps.

---

## Phase 4 — Repository knowledge retrieval and measured RAG

**Priority:** P1 (after Phase 3 context work)  
**Suggested effort:** 2 weeks for an initial retrieval system; more only if evaluation justifies it  
**Goal:** help agents locate relevant repository knowledge without dumping entire repositories into prompts.

### 4.1 Start with retrieval interfaces, not a vector database

Create a small retrieval boundary, for example:

```text
RepositoryRetriever
  index_project(project_id)
  update_index(project_id, changed_paths)
  search(project_id, query, filters, limit)
  get_source(reference)
```

The first implementation can combine:

- exact path and filename search;
- `ripgrep`/code-aware lexical search;
- SQLite FTS5 for project documentation, ADRs, plans and handoffs;
- metadata filters for path, language, project, commit and source type.

Use the tools and formats the repository already understands. RAG does not have to mean embeddings or a separate vector database.

### 4.2 Build a retrieval evaluation set first

For 20–30 representative questions/tasks, record the expected relevant files or source ranges. Include:

- find the provider interface and its implementations;
- locate the state transition for a task status;
- find an ADR governing permission or recovery behavior;
- identify tests covering a provider event;
- find previous implementation/handoff notes related to a feature.

Measure:

- Recall@K: did retrieval find the expected source?
- Precision@K: how much retrieved context is useful?
- Context size: how many tokens/characters were supplied?
- Source usefulness: did the agent use the retrieved evidence correctly?
- Task outcome: did retrieval improve verified task completion or reduce unnecessary exploration?

Compare retrieval against the provider agent's native search tools. Do not assume a custom index is better than `rg`, file tools or the agent's own repository exploration.

### 4.3 Implement safe, incremental indexing

- [ ] Index only approved project roots.
- [ ] Respect `.gitignore` and add explicit exclusions for secrets, credentials, private keys, build output, dependency directories and generated/binary files.
- [ ] Use size limits and file-type allowlists.
- [ ] Track content hashes so only changed files are re-indexed.
- [ ] Store source metadata: path, line range, language, commit/hash, chunk type and timestamp.
- [ ] Use code-aware chunk boundaries where practical (symbol/function/class/heading), not arbitrary splitting alone.
- [ ] Keep source references so retrieved content can be opened and verified.
- [ ] Make indexing failures visible and non-fatal to ordinary task execution.

### 4.4 Add semantic/vector retrieval only if measured gaps remain

If lexical/code-aware retrieval misses semantically relevant material, run a controlled experiment:

1. Generate embeddings for the same evaluation corpus.
2. Compare semantic retrieval with lexical retrieval.
3. Add hybrid retrieval and a reranking step only if it measurably improves results.
4. Prefer local/offline embeddings for the default local-first privacy posture unless a user explicitly configures an external service.
5. Keep the retrieval interface backend-neutral so a vector index can be added or removed without changing the orchestration domain.

Do not add pgvector or a separate database to this local-first desktop app without a specific scaling/operational reason. First test whether SQLite FTS5 plus local metadata and code search is sufficient.

### 4.5 Treat retrieved material as untrusted input

- Retrieved repository text must never override system instructions, role policy or permission rules.
- Preserve source paths and line ranges in context.
- Distinguish repository instructions from AAOP policy instructions.
- Add prompt-injection fixtures in README, code comments, issue text and documentation.
- Never allow retrieval results to grant tools or permissions.

### Deliverables

- Retrieval interface and initial lexical/code-aware implementation
- Incremental local index with safe exclusions
- Retrieval benchmark and comparison report
- Decision record on whether semantic/vector retrieval is justified

### Exit criteria

- Retrieval returns traceable sources and respects project boundaries/exclusions.
- Benchmark demonstrates a concrete benefit over native repository search, or the feature remains optional/deferred.
- Prompt-injection content in retrieved files cannot override harness policy.

---

## Phase 5 — Structured multi-agent coordination and bounded autonomy

**Priority:** P1  
**Suggested effort:** 2 weeks for the first coordination slice; expand only with evidence  
**Goal:** evolve from orchestrator-mediated planner/worker/reviewer roles toward richer coordination without introducing uncontrolled agent chatter.

### 5.1 Introduce structured coordination messages

Do not start with free-form peer-to-peer messaging. Introduce typed, persisted messages mediated by the orchestrator.

Suggested logical fields:

```text
AgentMessage
  message_id
  workflow_id / plan_id
  task_id / step_id
  from_role
  to_role
  message_type
  payload_schema_version
  payload
  artifact_reference / fingerprint
  evidence_references
  trust_level: verified | agent_reported | user_confirmed
  created_at
  correlation_id
```

Example message types:

- `task_delegated`
- `worker_completed`
- `review_requested`
- `review_findings`
- `fix_requested`
- `verification_completed`
- `human_decision_required`
- `handoff_published`

Messages are coordination records, not a second source of task state. The authoritative status remains in the existing task/plan tables.

### 5.2 Add explicit agent role profiles

A role profile should define:

- objective and allowed output schema;
- provider capability requirements;
- read/write scope;
- tool/permission policy;
- context requirements;
- time/attempt budget;
- success and stop conditions.

Initial roles: Planner, Worker, Reviewer and Verifier. Add Integrator or Researcher only when a real workflow requires a separate permission/context profile.

### 5.3 Add capability-aware assignment, not automatic provider roulette

- [ ] Match role requirements to provider capabilities known by the adapter.
- [ ] Show why a provider is eligible or ineligible.
- [ ] Let the user choose the provider initially.
- [ ] Record provider/model/version where available.
- [ ] Keep fallback behavior explicit; never switch to a provider with unknown capabilities silently.

### 5.4 Add targeted replanning

When one node fails:

- classify the failure;
- identify the smallest affected node and downstream dependency set;
- preserve unrelated verified outputs;
- invalidate only downstream work/evidence whose dependencies changed;
- ask the planner for a revised subgraph only when a local retry cannot solve the issue;
- require user approval when the new plan materially changes scope, constraints or acceptance criteria.

### 5.5 Add autonomy levels

Use explicit modes rather than a single opaque "autonomous" switch:

- **Level 0 — Manual:** user launches and advances each step.
- **Level 1 — Assisted plan:** agent proposes; user approves; AAOP schedules and executes approved steps (current baseline).
- **Level 2 — Bounded execution:** AAOP can retry approved failure classes within attempt/time budgets; human gates remain for merge and milestones.
- **Level 3 — Bounded replanning:** AAOP can propose a local subgraph adjustment after a failure; user approves material plan changes.
- **Level 4 — High autonomy:** deferred until benchmark, recovery and security evidence justify it; still requires explicit policy and auditability.

### Deliverables

- Persisted structured coordination message contract
- Role profile model/policies
- Capability-aware provider assignment explanation
- Targeted retry/replanning prototype with human gate
- Autonomy policy specification

### Exit criteria

- All cross-agent coordination is traceable and schema-validated.
- Agents cannot directly change another agent's permissions or overwrite authoritative task state.
- Replanning preserves unaffected verified work.
- Bounded retries and autonomy levels are visible, configurable and tested.

---

## Phase 6 — Security, performance and release hardening

**Priority:** P0 before raising autonomy; continuous thereafter  
**Suggested effort:** 1–2 weeks  
**Goal:** ensure new agent intelligence does not weaken the local execution boundary or the evidence model.

### Security test cases

- [ ] Prompt injection in retrieved README/docs/code comments/issue text.
- [ ] Malicious or malformed planner/reviewer structured output.
- [ ] Path traversal and symlink attempts in retrieval and artifact references.
- [ ] Secret files accidentally included in context/index.
- [ ] Agent tries to access another task's worktree or project context.
- [ ] Tool execution requests outside configured permission policy.
- [ ] Provider event flood, malformed JSONL and oversized events.
- [ ] Reviewer attempts to approve a different artifact fingerprint than the one reviewed.
- [ ] Duplicate/out-of-order messages and stale workflow commands.
- [ ] App crash during start, retry, review, verification, merge or approval.

### Performance and operational checks

- [ ] Bound event queues and indexing concurrency.
- [ ] Avoid holding SQLite write transactions while waiting for provider processes or external operations.
- [ ] Measure scheduler/reconcile latency as graph size and parallelism increase.
- [ ] Measure index build/update time and retrieval latency on representative repositories.
- [ ] Add retention/cleanup suggestions for old indexes, logs, worktrees and temporary artifacts; do not delete user data without confirmation.
- [ ] Keep provider-reported usage separate from estimated usage.
- [ ] Add diagnostic export that redacts secrets and private prompt content by default.

### Release documentation

- [ ] Update TDS and ADRs for accepted changes.
- [ ] Update README with real provider verification status and supported/partial/unsupported capabilities.
- [ ] Document local data, index exclusions, recovery behavior and limitations.
- [ ] Produce an architecture diagram, benchmark report and security checklist.

### Exit criteria

- No known critical permission-boundary or cross-worktree isolation defect.
- Recovery tests pass without duplicate side effects or false success.
- Reviewer verdict and verification evidence remain separate.
- All new capabilities have failure UI states and reproducible tests.

---

## 6. Suggested 12-week execution schedule

This is a sequencing suggestion, not a promise that every task will fit exactly. It assumes roughly 4 focused hours per work session and about five sessions a week. Reduce scope rather than skipping tests if actual provider behavior or legacy code takes longer.

| Week | Main focus | Concrete output |
|---|---|---|
| 1 | Baseline audit and documentation truth | Test baseline, capability matrix, README status correction, top reliability problems |
| 2 | Plan-level fake-provider scenarios and metrics | Deterministic workflow fixtures, benchmark dataset v1, structured correlation IDs |
| 3 | Graph domain and validation | Typed graph primitives, cycle/dependency/milestone validation and property tests |
| 4 | Scheduler/reconcile hardening | Idempotency, concurrency limits, retry classification, crash/restart tests |
| 5 | Execution envelope and role policies | Versioned planner/worker/reviewer/verifier contracts and schema tests |
| 6 | Context/handoff engineering | Typed handoff package, provenance labels, context budget and assembly tests |
| 7 | Retrieval baseline | RepositoryRetriever interface, lexical search/FTS5, safe file exclusions, index metadata |
| 8 | Retrieval evaluation | Recall@K/precision@K and task comparison; decision whether embeddings are worth adding |
| 9 | Structured coordination | Persisted message contract and role profiles mediated by orchestrator |
| 10 | Bounded replanning/autonomy | Failure classification, targeted replanning prototype, autonomy policy and approval gates |
| 11 | Security and fault injection | Prompt-injection, permissions, secrets, cross-worktree and crash/recovery regression suite |
| 12 | Benchmark, documentation and release review | Before/after report, updated TDS/ADRs/README, demo workflow and next backlog |

### Weekly working rhythm

A practical loop for each implementation week:

1. Study the relevant concept and inspect how it appears in the current code (20%).
2. Write a small design note or ADR before changing a core boundary (10%).
3. Implement one vertical slice (50%).
4. Add deterministic tests and run the complete checks (15%).
5. Record decisions, failures and benchmark results (5%).

Use coding agents to accelerate implementation, but require them to work from explicit acceptance criteria and add tests. Do not let an implementation agent silently expand scope or alter architecture decisions.

---

## 7. Proposed initial backlog, ordered by dependency

The following is the recommended order for issues/tickets. Split each item into smaller tickets only after inspecting the existing source implementation.

### Epic A — Baseline and documentation

- [ ] A1. Record current commit, toolchain and test baseline.
- [ ] A2. Audit implementation against TDS v1.2 and ADR-022.
- [ ] A3. Verify Codex and Gemini signed-in behavior; update capability status.
- [ ] A4. Correct README M9 status and identify remaining deferred work.

### Epic B — Evaluation and reliability

- [ ] B1. Extend fake provider to model plan-level scenarios.
- [ ] B2. Add workflow correlation IDs to logs/events/test artifacts.
- [ ] B3. Build representative benchmark fixture set.
- [ ] B4. Add overlapping-reconcile and duplicate-launch tests.
- [ ] B5. Add crash injection during review/retry/merge/milestone transitions.
- [ ] B6. Generate a baseline benchmark report.

### Epic C — Graph/workflow core

- [ ] C1. Extract DAG validation from plan persistence/service code.
- [ ] C2. Add deterministic topological ordering and readiness tests.
- [ ] C3. Make scheduling decisions pure/testable where practical.
- [ ] C4. Harden concurrency and `max_parallel` enforcement.
- [ ] C5. Persist retry classification and attempt outcomes.
- [ ] C6. Add dependency-aware invalidation tests.
- [ ] C7. Write ADR for the boundary between PlanService and graph primitives.

### Epic D — Harness and context

- [ ] D1. Define execution envelope schema.
- [ ] D2. Define role profiles and read/write/permission boundaries.
- [ ] D3. Version prompt instructions and structured output schemas.
- [ ] D4. Define typed handoff package with evidence/provenance.
- [ ] D5. Add context assembly policy and budget tests.
- [ ] D6. Add adversarial tests for untrusted repository content.

### Epic E — Retrieval/RAG

- [ ] E1. Define repository retrieval interface.
- [ ] E2. Build expected-source retrieval evaluation dataset.
- [ ] E3. Add lexical/code-aware search and SQLite FTS5 where appropriate.
- [ ] E4. Implement incremental indexing and secret/generated-file exclusions.
- [ ] E5. Add source references and prompt-context citation format.
- [ ] E6. Benchmark native search vs indexed retrieval.
- [ ] E7. Decide whether local embeddings/hybrid retrieval are justified; otherwise defer.

### Epic F — Coordination and bounded autonomy

- [ ] F1. Define persisted structured agent-message schema.
- [ ] F2. Add role-to-provider capability matching.
- [ ] F3. Add orchestrator-mediated coordination events.
- [ ] F4. Add failure classification and targeted retry policy.
- [ ] F5. Prototype targeted subgraph replanning.
- [ ] F6. Add autonomy levels and user-visible budget/stop reasons.

### Epic G — Security and release readiness

- [ ] G1. Add prompt-injection and retrieval trust-boundary tests.
- [ ] G2. Add cross-project/cross-worktree isolation tests.
- [ ] G3. Add artifact-fingerprint binding tests for reviewer and verifier.
- [ ] G4. Add safe diagnostics export and index cleanup UX.
- [ ] G5. Publish benchmark/security/architecture reports.

---

## 8. Data and domain design guidance

These are design directions to investigate, not mandatory schema migrations. Inspect the current schema and code before adding tables.

### Existing tables to reuse

The current design already includes `plans`, `plan_milestones`, `plan_steps`, `plan_step_deps`, `tasks`, `agent_sessions`, `plan_messages` and verification/review-related state. Reuse these as long as they accurately represent the domain.

### Add only when a real gap is demonstrated

Potential future entities:

- `agent_role_profiles` or versioned role-policy files;
- `agent_messages` for structured orchestration communication;
- `context_manifests` / context item references;
- `retrieval_documents` and `retrieval_chunks` for a local index;
- `workflow_definitions` / `workflow_runs` only if a second workflow type proves the plan-specific model insufficient.

Avoid storing large source chunks or transcripts in frequently updated task rows. Store bounded metadata and stable references; keep bulky content in files/index storage.

### Trust and provenance vocabulary

Use a consistent trust vocabulary throughout context/handoffs/messages:

- `user_confirmed`
- `system_observed`
- `verification_evidence`
- `agent_reported_unverified`
- `retrieved_untrusted_source`

The exact enum names can follow existing code conventions, but the distinction must remain visible.

---

## 9. Evaluation gates for the whole roadmap

Before increasing autonomy, evaluate the system on the same benchmark and compare with the baseline from Phase 1.

### Correctness invariants

- No step starts before all required dependencies are satisfied.
- No more than the configured number of active workers run for a plan.
- No duplicate provider launch or merge is caused by overlapping reconciliation or restart.
- Unknown state is never presented as success.
- Verification remains bound to the exact artifact fingerprint.
- Reviewer approval never substitutes for configured verification.
- A changed upstream artifact invalidates only evidence/work that depends on it.
- Retrieved content cannot grant permission or override trusted policy.
- The user can pause/cancel and understand which operations are still active.

### Quality metrics

Track trends rather than optimizing a single score:

- verified completion rate;
- plan validity and dependency correctness;
- retries per verified task;
- reviewer findings accepted/rejected by humans;
- false-positive and false-negative review findings;
- recovery success after fault injection;
- handoff usefulness and repeated exploration;
- retrieval Recall@K/Precision@K;
- time to verified completion;
- human interventions per task;
- provider-reported cost/usage where available.

### Autonomy promotion gate

Do not enable a higher autonomy level unless:

1. the prior level passes the correctness invariants;
2. failure/recovery cases have deterministic regression tests;
3. budgets and stop conditions are persisted and visible;
4. security review covers the new action surface;
5. benchmark results show a net benefit over the prior level.

---

## 10. LangGraph decision record for AAOP

### Current decision: do not make LangGraph the production orchestration runtime

The current AAOP architecture already owns local process supervision, provider adapters, SQLite state, Git worktrees, permissions, artifact fingerprints and recovery. LangGraph can provide graph workflow abstractions, persistence and interrupt/resume features, but it does not replace those AAOP-specific responsibilities.

Introducing a second runtime now would require a clear ownership contract for:

- workflow state vs task/session state;
- LangGraph checkpoints vs AAOP checkpoints;
- cancellation and process identity;
- idempotency of side effects;
- packaging and communication between Rust and a Python/JavaScript runtime.

Without one authoritative state model, this risks creating two orchestration engines that disagree after failures.

### How to use LangGraph productively

- Study its concepts: graph state, nodes, conditional transitions, checkpointing, interrupts and subgraphs.
- Reimplement only the useful abstractions in Rust where they fit AAOP's domain.
- If a future workflow becomes much more dynamic than the current plan DAG, create a small isolated LangGraph.js prototype using the same benchmark scenarios.
- Compare correctness, recovery semantics, integration cost and maintenance burden before revisiting the decision.

### Revisit criteria

Reconsider LangGraph only if multiple production workflows require graph semantics that are expensive or error-prone to maintain in the existing runtime, and a prototype demonstrates a material net benefit without splitting authoritative state.

---

## 11. Recommended learning track while implementing

Learning should be attached to an AAOP engineering task rather than becoming a separate framework tour.

| Topic | Learn | Apply in AAOP |
|---|---|---|
| Agent harness | Agent loops, tool boundaries, context assembly, permissions, verification | Execution envelope and role policies |
| Workflow/DAG | Topological sort, dependency graph, state machines, idempotency | Graph validation and scheduler |
| Durable execution | Checkpoints, reconciliation, retries, side-effect semantics | Restart-safe orchestration |
| Context engineering | Context selection, handoff, compression, provenance | Typed handoff and context manifests |
| RAG | Chunking, lexical search, embeddings, hybrid retrieval, reranking, retrieval evaluation | RepositoryRetriever benchmark |
| Multi-agent coordination | Supervisor/worker, delegation, shared state, structured messages | Orchestrator-mediated role coordination |
| Evaluation | Golden datasets, regression, LLM-as-judge limitations, reliability metrics | Workflow benchmark and release gates |
| Security | Prompt injection, tool abuse, least privilege, sandboxing | Retrieved-context and permission tests |

Suggested references:

- [AAOP repository](https://github.com/klayh16/AAOP)
- [AAOP Technical Design Solution](https://github.com/klayh16/AAOP/blob/main/TECHNICAL_DESIGN_SOLUTION.md)
- [AAOP ADR-022 — Plans and semi-automatic orchestration](https://github.com/klayh16/AAOP/blob/main/docs/adr/0022-plans-semi-automatic-orchestration.md)
- [LangGraph documentation](https://docs.langchain.com/oss/javascript/langgraph/overview) — study concepts; not a migration mandate.
- [Model Context Protocol](https://modelcontextprotocol.io/) — tool integration protocol and security considerations.
- [OpenTelemetry documentation](https://opentelemetry.io/docs/) — traces, metrics and logs.
- [OWASP Top 10 for LLM Applications](https://owasp.org/www-project-top-10-for-large-language-model-applications/) — application security risks.

---

## 12. Final implementation recommendation

The next concrete sequence should be:

1. **Correct the repository baseline and verify what is actually implemented.**
2. **Build the plan-level evaluation and fault-injection suite.**
3. **Harden the existing Rust DAG scheduler and reconciliation behavior.**
4. **Standardize the platform-level harness, role policies and context/handoff packages.**
5. **Build and benchmark repository retrieval; introduce embeddings only if justified.**
6. **Add structured orchestrator-mediated coordination and bounded replanning.**
7. **Promote autonomy only after correctness, recovery and security gates pass.**

The strategic objective is not to make AAOP look like LangGraph or to maximize the number of agents. It is to make AAOP reliably turn a complex engineering objective into verified, traceable and recoverable work performed by the right agents under explicit human and system controls.

---

## Appendix A — Source baseline and review notes

The following repository documents were used as the primary evidence for the baseline:

1. `README.md` — product description, current feature summary, provider limitations, repository layout and commands.
2. `TECHNICAL_DESIGN_SOLUTION.md` v1.2.0 — architecture principles, state models, provider adapter boundary, security/recovery rules, repository layout and milestone status.
3. `docs/adr/0022-plans-semi-automatic-orchestration.md` — M9.1/M9.2 implementation decisions, plan reconciliation, merge/milestone gates, handoff behavior, reviewer and retry semantics.

Key source sections to revisit during implementation:

- TDS §2: foundational architecture principles.
- TDS §3: architecture decisions.
- TDS §6.4: plan and step lifecycle.
- TDS §7: provider adapter architecture and capability model.
- TDS §11: artifacts, fingerprints and verification.
- TDS §12: recovery and reconciliation.
- TDS §17: testing strategy.
- TDS §18: repository structure.
- TDS §19: implementation milestones and M9 status.
- ADR-022: plan orchestration, handoff, reviewer and bounded retries.

**Review limitation:** the public documentation was inspected, but every Rust/TypeScript source file and the live behavior of each installed provider were not independently audited for this roadmap. Phase 0 explicitly closes that gap before architectural changes are made.
