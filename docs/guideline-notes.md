# Guideline notes (source material for the AAOP user guide)

These notes record how AAOP behaves after the MVP, why it changed (the user feedback behind it) and how to use it. They are the raw material for a future user guide, not the guide itself.

Decisions and rationale live in the TDS and ADRs; this file is about what a user sees and does. **Update it whenever product behaviour changes.**

Each section has four parts:
- **Behaviour:** what AAOP does now.
- **Why:** the feedback that led to it.
- **How to use:** what the user clicks or types.
- **Caveats:** limits and things to watch.

---

## 1. A task is a conversation

References: ADR-021, commits `9be8bc5` and `b933074`.

**Behaviour**
- When the agent finishes a turn, the task shows **Your turn**. It does not end.
- The panel shows:
  - the agent's last reply, without its checkpoint block;
  - a follow-up box with **Send** (⌘↵);
  - **Finish task**.
- **Finish task** runs the project's verification presets:
  - if presets exist, the task becomes Succeeded or Failed;
  - if there are none, it becomes Completed · unverified.
- Follow-ups do not count as new attempts.
- **Stop** ends the current turn and hands the task back (Your turn). It does not cancel the task.
- A failed or crashed turn still makes the task Failed.

**Why**
- A task used to end with its first turn, with no way to keep working in it.
- The user wanted one task to carry a large job, or several jobs in a row, until they decide it is finished.

**How to use**
1. Launch the task.
2. Read the reply in Your turn.
3. Send the next instruction, as often as needed.
4. Press **Finish task** when the work is done.

**Caveats**
- Claude Code continues the same conversation (`--resume`).
- Codex and Gemini cannot resume from AAOP yet. Their next turn starts a new conversation from the task, its checkpoint and the request; the panel says so.
- Each turn is a separate detached process, so turns survive AAOP quitting.

## 2. Task or plan?

**Behaviour**
- A **task** is one clear piece of work on one branch, with a conversation.
- A **plan** turns documents or a description into milestones and steps. Each step is a task, and the steps run in dependency order.

**Why:** the user found tasks suited to small, already-planned work, and asked how to build something the size of the TDS.

**How to use**
- **Use a task for:** a bug, a feature or a refactor that fits one branch.
- **Use a plan for:** a design document with milestones, or a new application.
- **Without a plan, a large job can still be one task per milestone:**
  1. Give the task the objective "Implement milestone N per `<doc>` §…".
  2. Turn 1: "read the document and propose a plan, no code".
  3. Approve the plan in follow-ups, then ask for "backend", "UI" and "fix X".
  4. Press Finish.
  5. Merge the branch by hand before creating the next task.

## 3. Plans: how they run

References: Milestone 9.1, ADR-022, commits `21f0231` and `fe8f7db`.

**Behaviour**
- **The plan branch:** a plan has its own branch, `aaop/plan-<title>-<id>`, with its own worktree.
- **Starting steps:** steps start when the steps they depend on are merged or skipped and their milestone is open. At most N run at a time; the user chooses N, from 1 to 4 in the dialog.
- **Where a step runs:** each step runs as a task in its own worktree, created from the plan branch as it is at that moment, so it sees the code of every merged step.
- **After a turn:** AAOP presses Finish for turns it started, so the checks run. Then the step:
  - is **Ready to merge** when the checks pass;
  - **Needs you** when it failed, is blocked or finished unverified;
  - is **With you** when the user is talking to its agent.
- **Merge gate:** the user presses **Merge into `<plan branch>`**. AAOP records the step's worktree as a snapshot commit without touching it, so its verification stays valid, and merges it with `--no-ff`.
- **Conflict:** the merge is aborted and the step shows **Conflict**. **Ask the agent to resolve** has the step's agent merge the plan branch into its own branch and fix the conflict; then the checks run again.
- **Milestone gate:** when every step of a milestone is merged or skipped, the user presses **Approve milestone** to open the next one. Approving the last milestone finishes the plan.
- **Branches:** AAOP never merges on its own and never touches the repository's own branches. Merging the plan branch into `main` is the user's job.
- **Restarts:** the orchestrator reads its state from the database, so a plan carries on after AAOP restarts.

**Why**
- Large documents need milestones, dependent and parallel steps, and later steps need earlier code.
- The user chose a semi-automatic level: the agent proposes and the user approves merges and milestones.

**Caveats**
- A step's task cannot be launched by hand while the step is pending.
- **Needs you** collects everything waiting for the user:
  - merges;
  - milestone approval;
  - conflicts;
  - failed or unverified steps;
  - steps waiting with the user.

### Plan settings

- **Settings** in a plan's header opens the plan's settings screen (‹ Back to plan returns). They change at any time until the plan ends:
  - **Running:** steps at the same time; automatic retries per step (default **3**).
  - **Review:** the reviewer.
  - **Automation** (ADR-024):
    - **Accept steps without checks automatically** (default on): with no checks, a step the reviewer approved is accepted by AAOP, and the task's note says so. Without a reviewer the step still waits for you.
    - **Merge automatically** (default off): ready steps merge, and milestones are approved and the next one opened, without you. AAOP still stops at a conflict, when the plan branch fails its checks, and while the plan is paused.
    - **Final review by you** (default on, ADR-028): even with Merge automatically, the last milestone (and the last one after each reopening) waits for you, so a plan is done only when you approve it. The plan's note says "The last milestone waits for you".
- **When the changes take effect:**
  - More steps at a time starts waiting steps at once.
  - Fewer steps at a time stops nothing; no new step starts until the count is below the new limit.
  - Retries apply to later failures. A step that already used up its retries waits for **Ask the agent to fix**.
  - Turning the reviewer off lets a review already under way finish.
- The header line shows the current settings: "up to N at a time · M retries per step · reviewer on/off", plus "auto accept", "auto merge" and "final review by you" when on.

### Reopen with changes (ADR-028)

- **When:** a plan is done, you try the result, and something is not right, or you want more. **Reopen with changes…** on the plan's header (Claude Code plans).
- **What to write:** what is missing or wrong, and anything to add or change. Concrete is better: "the OCR misses the date on Điện Máy Xanh invoices" rather than "OCR is bad".
- **What happens:**
  1. The planning agent reads the plan branch as it is now and your note, and proposes **one or more new milestones** after the finished ones: fixes, new features or changes, as many as the work needs.
  2. The draft shows the finished milestones folded and locked ("Done in earlier rounds"), a "Reopened · round N" line, then the new milestones, numbered on from the old ones. Discuss and edit them as with any draft; the finished part cannot change.
  3. **Approve new milestones** runs them on the same plan branch, with the same checks, reviewer and gates. Nothing runs before you approve.
  4. **Discard changes** drops the new milestones; the plan is done again.
- **You can reopen as many times as you need.** Each reopening is a round; the discussion keeps your notes.
- **Not possible when** the plan's worktree was removed: start a new plan from the plan branch instead.
- **Ask me questions first** (on by default when the plan has requirements): the interviewer asks about what your note leaves unclear, then updates `docs/plan/REQUIREMENTS.md` with a "Changes in round N" section, and the planning agent proposes the milestones from it (ADR-031).

### More room for the steps

- **Hide the plan list** with the arrow beside New plan: it folds into a thin rail with a + (new plan) and one state icon per plan (hover for its name and progress; a dot marks a plan that needs you; click to switch).
- **Hide the discussion** with the arrow at the start of its header: the rail shows the message count, a pulsing dot while the planning agent works and a dot for messages that arrived since you hid it.
- Each stays as you left it. When the plan area is too narrow for two columns, Steps and Discussion are tabs instead.

### Plan graph (ADR-032)

- **List / Graph** above the steps of any plan (draft or running) switches how they are shown; the choice is remembered per plan.
- **Columns are milestones**, left to right, with "3/5 merged" and a progress bar. In a column, a step sits below the steps it depends on. Milestones done in an earlier round are faded.
- **Lines are direct dependencies.** A dependency already implied by a longer chain is hidden until you point at one of its ends, so the graph stays readable.
- **Each card:** a colour bar for its state (the legend is at the bottom left), the title on up to two lines, the key, and chips: "Ready" (can start now), "↻ 2" (automatic retries), "✓ Reviewed".
- **Point at a step** to light the unfinished steps it waits for and read why below the graph ("m3-tests waits for m3-conflict, which has not started; …").
- **Click a step** to open its details beside the graph: state and reason, objective, criteria, what it depends on and what needs it (click one to move to it), the review, and the same buttons as in the list (Merge, Ask the agent to resolve, Fix, Skip, Open task; in a draft, Edit in list). Esc closes it. **Double-click** opens the task directly.
- **Critical path** lights the longest chain of unfinished steps (each step counts one): the work that decides when the plan can finish. The line above the graph counts steps ready to start, running and needing you.
- **Fit** shows the whole plan; **Minimap** adds an overview. The graph opens readable at the top left.
- **Editing a draft on the graph** (while no agent works on it):
  - **Make a step wait:** drag from the dot on a card's right edge to another card.
  - **Remove a dependency:** click the line, then Delete or "Remove this dependency"; or ✕ beside it in the step's details.
  - **Move a step:** drag its card to another milestone's column, or pick the milestone in its details.
  - **Add a step:** "+ Add step" at the foot of a column (title and what it should do; add criteria in the list). **Remove a step** from its details.
  - **⌘Z** or Undo on the notice puts back the last change. Each change is saved at once, as in the list.
  - **Refused:** a loop, or a step waiting for one in a later milestone; the notice says why and nothing is saved.
  - **Warned (the change is made; undo it if it was a mistake):** removing a dependency when the waiting step mentions the other or talks about the same things, leaving a step in a later milestone waiting for nothing, or removing a step others waited for. A step that starts too early still goes through checks, review and retries; the worst case is extra agent turns and a step that needs you.

### Request changes at a milestone (ADR-031)

- **When:** a milestone waits for your review and something you tried is wrong. **Request changes…** beside Approve.
- **What happens:** AAOP adds one fix step to the milestone (`m1-fix-1`, "Fix: …") after its merged steps. It runs with the same checks and reviewer; when it is merged, the milestone checks run again and it comes back to you. You can ask again as often as needed.
- **For bigger changes** (several steps, a new feature), approve and use Reopen with changes once the plan is done.

### Acceptance criteria and what you try yourself (ADR-028)

- **Each criterion says who checks it**, shown as a label in the draft and chosen in the step editor:
  - **Test**: a test or check command proves it; the step adds or updates that test;
  - **Reviewer**: the reviewer can tell from reading the change;
  - **You**: only a person trying the product can tell (device features, look and feel, real data).
- **Write them observable, with data:** "`add milk` then listing prints `1. [ ] milk`", not "adding works well". The planning agent is asked to write them this way; edit any that are vague before approving.
- **"You try at the review"** under each milestone in the draft: what to try in the running product when the milestone is done. Edit it with **Edit checklist**, one item per line.
- **At the milestone review** the plan page lists that checklist and the steps' "You" criteria under "Try it yourself before approving", with tick boxes for your own use. Ticks are saved, and the milestone's line in the step list shows "2/4 tried". Approving does not require ticking them.
- **The reviewer also reads `docs/plan/REQUIREMENTS.md`** when the plan has one, and asks for changes when a step contradicts its Out of scope or Decisions.
- **The reviewer answers each Test and Reviewer criterion** (✓ met / ✗ not met, with a note). One that is not met means the step goes back to its agent, and the agent is told which.
- Older plans' criteria count as Reviewer.

### Toasts

- A successful action shows a short confirmation with an icon in the bottom-right corner, for about 2 seconds. For example: plan created, settings saved, step merged, task accepted, follow-up sent.
- Errors still show where they happened and stay until the next attempt, so nothing important disappears on its own.
- **Why here and not on the project:** they belong to one plan; project settings (checks, worktree setup) apply to everything in the project.

## 4. Creating a plan

Reference: commit `9eb8afb`.

**Behaviour**
- **Project:**
  - **Existing project:** a Git project already added.
  - **New project:** choose a parent folder and a name. AAOP creates the folder with an empty Git repository on `main` and an empty first commit, and never reuses an existing folder.
- **What to build:** import documents, describe the work directly, or both. At least one is required.
  - **Import files…** takes several files from anywhere: up to 10 MB each and 30 MB together.
  - **Describe it** is the direct description. It is saved as `docs/plan/BRIEF.md`.
- On creation, AAOP creates the plan branch and commits the documents to `docs/plan/` on it, so every step and every provider can read them. They travel with the code when the plan branch is merged.

**Why**
- The file picker only accepted files inside the project and failed silently.
- Only one file could be chosen.
- The notes field was secondary, although people without a planning document need to type the description.
- There was no way to start a brand-new project.

**How to use**
1. Choose New plan.
2. Pick a project, or create one.
3. Enter a title.
4. Import files and/or describe the work.
5. Choose the number of steps that may run at the same time.
6. Press Create plan.

## 4a. Clarify before planning (ADR-029)

- **Where:** a new plan's page, before any steps exist. The header shows Describe › **Clarify** › Plan › Run.
- **Ask me questions first** (recommended) or **Skip, plan now**. Skip when your documents already settle users, scope, platforms, data and what "done" means.
- **The interviewer** reads your description, documents and the repository without changing anything, and asks only what changes what gets built. "How clear it is" shows each area as Clear, Assumed or Missing.
- **Answering:** pick an option (the **Recommended** one is labelled), and/or tick **Other / add details** and write in your own words; the box grows as you type, and several lines are fine. Your words go **with** the option you picked (both are sent); untick Other to keep the text without sending it. Or tick **Let the agent decide**, which clears the rest. The line under each question says what will be sent ("Sent: Formula + your note"). Unanswered questions are left to the agent too, and appear under Assumptions.
- Each question keeps its own choices, even when a later round reuses question numbers; a later round's repeated ids are renamed `r2-q1`…
- **Rounds:** **Send answers** may bring a few follow-up questions, at most 3 rounds. **Enough, write the requirements** stops at any time.
- **Requirements:** the result is `docs/plan/REQUIREMENTS.md` on the plan branch (Goal, Users, In scope, Out of scope, Decisions, Acceptance, Assumptions). Read **Assumptions** carefully, edit anything, **Save changes**, then **Plan from these requirements**. The planning agent follows this file over your other documents, and builds acceptance criteria and milestone checklists from its Acceptance section.
- **Later:** the plan page has a **Requirements** link to read them again.
- If the interviewer returns nothing usable, the page says so: **Try again**, or skip to planning.

## 5. Reviewing and discussing the draft

Reference: commit `f498763`.

**Behaviour**
- **Ask the planning agent:** a read-only Claude Code session reads `docs/plan/` and proposes milestones and steps. It runs in the plan worktree and does not occupy the project folder.
- **Reading the draft:**
  - each milestone is a section;
  - each step is a card that opens to show the full objective, the acceptance criteria as a list, what to read first and the constraints;
  - **Expand all / Collapse all**.
- **Editing:** **Edit** on a card opens a form for that step only; **Save step** saves the whole outline at once. Add, remove and move steps, and rename milestones, from the same view.
- **Discussing:** **Discuss with the planning agent** sits beside the draft.
  - Each message continues the planning conversation and carries the current outline, so the agent sees manual edits.
  - A request for changes replaces the draft and notes what changed, for example "Updated the plan: +2 steps, −2 removed, 2 changed". A question gets an answer and leaves the outline as it is.
  - One message at a time: the steps are locked while the agent works.
- **Start over:** re-runs the planning agent from scratch and replaces the draft, including manual edits, so it asks for confirmation.
- **Panes:** the plan list, the task list and the discussion panel can be resized by dragging the edge or with ←/→ on it; double-click resets. Widths are remembered. When the plan area is narrow, the draft shows **Steps / Discussion** tabs.
- **Approve plan:** creates one task per step and starts the plan. It is disabled while the outline has problems: a cycle, an unknown dependency, or a dependency on a later milestone.

**Why**
- The draft was a wall of input fields: steps ran into each other and the objective boxes were short.
- There was nowhere to talk to the agent about the plan.
- The list pane could not be resized.

## 6. What each field in the plan screens means

**New plan dialog**
- **Project:** an existing Git project, or a new one.
- **Title:** names the plan and its branch.
- **Documents:** files copied to `docs/plan/`.
- **Describe it:** saved as `BRIEF.md`.
- **Steps running at the same time:** how many steps may run at once.

**Plan header**
- the status badge;
- the project;
- what the plan was built from (document names or "your description");
- the plan branch;
- progress ("x/y steps merged");
- the reason for the current status.

**A step**
- **Key:** a short id used in dependencies.
- **Title:** also the task title.
- **Objective:** what the agent builds; the core of its prompt.
- **Depends on:** keys that must be merged first.
- **Read first:** documents or sections the agent must read before it starts.
- **Acceptance criteria:** they become the task's AC1, AC2… for review. They are **not** checks; the checks are the project's verification presets.
- **Constraints:** limits the agent must respect.

**A running plan**
- **Pause / Resume** and **Cancel plan**;
- **Needs you**: merge, conflict, skip and milestone approval;
- the steps per milestone, with **Open task**.

## 7. Cancel and Pause

**Behaviour**
- **Cancel plan:**
  - stops running step agents (process group). A step that is still starting is stopped once it has started;
  - cancels every step that is not merged, and its task;
  - keeps the plan branch, including merged work, and the step worktrees. Nothing is deleted and `main` is untouched.
- **Pause:**
  - does **not** stop running agents; they finish their current turn;
  - no new steps start;
  - turns that finish wait for the user (With you) instead of being finished automatically.
  - the step's task says why: its header shows **Plan paused**, and Your turn reads "The plan is paused, so AAOP won't finish this turn for you", with a **Resume plan** button. Resuming lets AAOP finish that turn and carry on.
- **Other reasons a plan step waits on its task screen:**
  - **You worked with the agent in that step** (sent a follow-up yourself): AAOP leaves finishing to you. Finish the task and the plan carries on.
  - **Milestone review:** the plan waits for you to review the milestone on the plan page.
- **To stop one agent now:** open its task and press **Stop**.

**Caveats:** users may expect Pause to stop agents. Say clearly that it does not.

## 8. Checkpoints

**Behaviour**
- A checkpoint is a task's summary of what is known, not its transcript. It holds four lists, and each entry records its source: app, agent or user.

  | List | Content |
  |---|---|
  | **Confirmed** | AAOP adds "Last session", "Changed files" (up to 30) and the verification verdict. |
  | **Rejected hypotheses** | Ideas tried and ruled out. |
  | **Next steps** | Work suggested next. |
  | **Open questions** | Questions still open. |

- **When it is written:**
  - after every turn, AAOP's facts plus the agent's `aaop_checkpoint` block (20 items per list, 500 characters per item);
  - after every verification;
  - when the user edits it in the task's Checkpoint tab. Saves are optimistic: a newer version wins over a stale edit.
- **Where it is stored:** every write adds a new version in SQLite (table `checkpoints`); old versions are kept.
- **Agent entries** are shown as unverified until the user confirms them.
- **Where it is used:**
  - a fresh relaunch (Launch again);
  - follow-ups on providers that cannot resume;
  - plan handoffs (section 9).

## 9. Handoffs between plan steps

Reference: commit `888b79a`.

**Behaviour**
- **The handoff note:** when a step is merged, its note is committed as `docs/plan/handoffs/<key>.md` on the plan branch. It contains:
  - what was done;
  - files changed;
  - known facts, ruled-out ideas, open questions and what was left for later. Agent entries are marked unverified;
  - the check verdict.
- **A step's prompt carries:**
  - the full notes of its **direct** dependencies;
  - short summaries of its **indirect** ancestors (nearest first, each once);
  - a pointer to `docs/plan/handoffs/`.
- **Budget:** about 6,000 characters; what does not fit is named, with a pointer to the files. Example: for A → B → C, step C gets B's full note and A's summary.
- **Also shared:** the merged code (the plan branch) and `docs/plan/`.
- **Not shared:**
  - other agents' conversations;
  - code of steps still running in parallel;
  - agent-to-agent messages (deferred, TDS §1.4).

**Why**
- Step prompts used to carry at most five "confirmed" lines from direct dependencies only.
- Two of those five lines were AAOP's own bookkeeping.
- Ruled-out ideas and open questions were lost.

**Caveats:** steps merged before `888b79a` have no handoff file, but later prompts still build their notes from the checkpoints.

## 9a. Reviewer, automatic retries and plan-branch checks (M9.2)

**Behaviour**
- **Without checks:** if the project has no verification presets, a step finishes unverified.
  - The reviewer still runs, since it is the only automatic look at the work.
  - When it approves, the step still waits for you to **accept** its task (a verdict is not evidence); then it can be merged.
  - New plan and the plan header warn when the project has no checks, with **Add checks**.
  - Turns AAOP finishes for a plan say "finished by AAOP for the plan".
- **Reviewer:** when a step's checks pass, a read-only reviewer agent (Claude Code) reviews the changes against the objective, the criteria and the constraints, with the handoff note and the diff. The step shows **Reviewing** meanwhile. The verdict, summary and findings (blocker/major/minor) appear on the step card and in the step's task.
  - **Approve:** the step becomes Ready to merge.
  - **Changes requested:** the step's agent fixes them automatically while retries are left. After that the step Needs you, with **Ask the agent to fix** (spends no retry) and **Merge anyway** (the checks passed).
  - **No verdict, or the reviewer could not run:** the step still reaches the merge gate, with a note.
- **Automatic retries** ("Automatic retries per step", 0–3, default 2):
  - failed checks go back to the agent with the failing command and the end of its output;
  - requested changes go back with the findings;
  - merge conflicts are resolved by the step's agent automatically.
  - The step shows "Automatic retry 1/2: …" while it runs.
  - Not retried: blocked steps (environment problems) and steps you are talking to.
- **Plan-branch checks:** when every step of a milestone is merged, AAOP runs the project's checks on the merged plan branch before the milestone gate.
  - **Pass:** **Approve milestone**.
  - **Fail:** **Re-run checks**, or **Approve anyway** after a confirmation.
  - **No presets:** the gate says the branch was not checked.
  - **Open the checks** shows the runs.

**Why**
- The user chose semi-automatic orchestration with a reviewer: an agent reviews each step and fixes what fails, within a budget, while the user still decides every merge and milestone.
- Steps that pass alone can break when merged; the milestone checks catch that.

**Caveats**
- The reviewer's verdict is advice; the checks are the evidence.
- The reviewer needs Claude Code installed, even when the plan's steps run on another provider. Turn it off with "Review each step with a reviewer agent".
- Every retry is a new turn of the step's agent and costs tokens.

## 9b. Agent sessions screens

**Behaviour**
- **The list:**
  - Tabs Active / Failed or unknown / All, plus a **Project** filter.
  - Rows are paged to fit the window.
  - Each row shows the session's title and then the project, the task when its name differs, and **Turn N** for a task's conversation.
- **Titles:** sessions AAOP starts for plans are named after their job: **Planning: <plan>**, **Plan discussion: <plan>**, **Review: <step>**. A task's turns carry the task's title.
- **A session's screen:**
  - **Header:** the full title (it wraps), with **Stop** beside it while the run is live; its tooltip says instructions cannot be sent to a running headless run.
  - **Next row:** the status as a prominent badge, then provider, origin and model.
  - **Status reason:** in plain words. **Completed** means the run ended normally (the CLI reported success); that is **not** proof the work is right, since the task's checks are.
  - **Timeline:** newest first, 50 events per page, with Newer/Older. On an older page, new events show as "N new events · Show newest".

**Why**
- The timeline put the newest event last and loaded everything at once.
- Titles were cut prompt lines, and the subtitle repeated the title.
- Stop sat far from the title, next to a confusing "Send instruction unavailable".
- "provider reported success" read like a verdict.

## 9c. Approvals screen

- **Each card starts with a summary** read by AAOP from the request (no AI, nothing sent anywhere):
  - **The agent says:** the short purpose Claude Code sends with Bash calls.
  - **What it does:** the programs it runs, the files it writes, edits or deletes.
    - Three or more written files fold into one line: "Writes 13 files: a, b, c and 10 more".
    - At most six lines; when more, the last says "and N more actions". Nothing is dropped silently.
  - **Risks:** each with a dot, red for high and amber for medium.
    - None and nothing in "What it does": "Reads only; nothing found that changes files."
    - None but it writes or runs something: "Nothing risky found: changes stay inside the project." Low risk does not mean read-only; read "What it does".
- **Risk level comes from the commands themselves:**
  - **High:** deleting files, `git push`, `git reset --hard`, discarding changes, `sudo`, `chmod`, a script downloaded and run, writing outside the project.
  - **Medium:** installing packages, network calls, in-place bulk edits, inline scripts, background processes.
  - **Not a risk:** cleaning up temporary files, or files the same command created.
  - A **high risk** tag is red.
- **Long commands start folded** to their first lines. Use **Show all N lines** to read the exact input.
- **Decided requests are paged,** 20 per page (‹ Newer · Older ›). The **Auto** tab lists what was allowed automatically.

### Approval rules and automatic approval (ADR-025)

- **Where:**
  - Settings → Approval rules holds rules for every project.
  - Projects → a project → **Settings** (on the project header) → Approval rules holds that project's rules and its automatic approval. The same screen holds worktree setup, verification presets and observation; the project page keeps tasks, worktrees and sessions.
- **Reading the list:** two groups, **Always ask** (red) and **Allow**, each sorted A→Z with its own add row (no kind to pick). One row per rule: pattern, note, Remove. A long pattern ends in "…" (hover for all of it); a long note shows one line, and clicking it shows the whole note. `*` and `Bash(*)` cannot be added.
- **How patterns match** (folded help under the rules): without `*`, `git push` matches that command alone or with arguments (not `git pushx`); with `*`, the whole part must fit (`npm run *` matches `npm run lint`, not `npx npm run lint`); `*production*` matches the text anywhere; `Write(src/*)` matches the tool with a path from the worktree root. `*` also matches `/`; there are no regular expressions; case does not matter.
- **Rules:**
  - **Always ask** (for example `git push*`, `*production*`, `npx prisma migrate*`) makes matching requests high risk. They always wait for you.
  - **Allow** (for example `npm run *`, `npx jest *`, `npm ci`) lets matching parts through when automatic approval is on.
  - A pattern matches each part of a command on its own; `&&`, `;` and `|` split a command into parts. `Write` / `Edit(src/**)` match tools.
- **Automatic approval per project** (tabs above the rules; the line under them explains the one chosen):
  - **Off** (default).
  - **My allow rules:** every part must match an allow rule.
  - **Low risk:** your rules, plus reading, building, testing and editing inside the project.
    - Each part is judged on its own: a risky part (such as `npm ci`, network) needs an allow rule, and then the safe parts around it still pass.
    - A risk of the whole command, such as running in the background, always waits for you.
- **Never automatic:**
  - high risk;
  - an Always ask match;
  - commands AAOP cannot fully read: `$(…)`, backticks, `eval`, `sudo`, `xargs`, a shell, inline scripts, `find -exec`.
    - **Unless you allow that exact command** (ADR-026). Add rule… on its card offers it read-only, never ticked at first, with a warning that AAOP cannot check what it runs. A red notice appears once it is ticked, and the button reads "allow anyway".
    - Only the command exactly as written passes: quotes count, spaces don't. A pipe into a shell is matched as the whole pipeline, and an inline script with its body. One changed character asks again.
    - Broad rules such as `find *` never cover these, so an old rule cannot suddenly allow `find . -exec rm -rf {} \;`.
- **Temporary files:** deleting or writing inside `/tmp` or `/var/folders` (or a folder this same command made with `mktemp`) is cleanup, not a risk. The card then says "Nothing risky found: it only cleans up temporary files".
  - Paths are checked folder by folder: `/tmpfoo` is not temporary, and a path with `..` never is.
  - Deleting a temporary folder itself or everything in it (`rm -rf /tmp`, `rm -rf /tmp/*`) is high risk: other apps' temporary files go too.
- **Substitutions that only read hide nothing:** `$(mktemp -d)`, `$(git rev-parse --show-toplevel)`, `$(sysctl -n hw.ncpu)`, `$(git ls-files … | grep …)` and the like no longer make a command unreadable. A substitution that runs anything else (`$(curl …)`, `$(rm …)`, a redirect, a nested substitution) still does.
- **Background jobs that are waited for** (`npm run lint & npm test & wait`) are not counted as left running in the background; `nohup`, `disown` and jobs never waited for still are.
- **Loops and conditions are read by the commands inside them:**
  - `do rm -rf "$f"` is judged as `rm -rf`, and `if grep -q x f` as `grep`. `done` and `fi` are not parts.
  - A loop header such as `for f in a b` is only a list. One built from `$(…)` cannot be checked, so it needs an exact allow rule; Add rule… offers it.
  - Deleting through a variable (`rm -rf "$f"`) is a real delete. Only a variable this same command set from `mktemp` counts as temporary.
- **Git global options are understood:** `git -C ../.. status`, `git -c k=v log` and `git --git-dir=… diff` are read by their subcommand (`status`, `log`, `diff`), so they count as safe reads and `git -C repo push` is still high risk. Pointing git at an absolute folder outside the project (`git -C /other/repo …`) adds a medium risk, "Runs git in another folder", so it is never allowed automatically without a rule.
- **Try a command** shows what AAOP would do with a command, without running it, and how it read each part: "Always ask: rule", "Allow: rule", "Safe built-in (counts in Low risk)", "Risky on its own", or "No rule matches". After a try, typing a pattern shows which parts of that command it would match.
- **Limits:**
  - It is a convenience, not a sandbox: `npm run x` runs whatever the project's `x` script does.
  - On the author's own history, Low risk with no rules would have allowed 38 of 166 past requests. Most of the rest used `$(mktemp -d)` or inline scripts.
- **Add rule… on a pending card** adds rules for that request without opening Settings:
  - The dialog splits the command into parts, each with a suggested pattern you can edit: the program and its subcommand (`git commit`, `npm run -s lint`, `npx tsc`), a tool with its path (`Write(src/a.ts)`), or a short command as it is (`node -v`). A pattern without `*` already allows more arguments.
  - **Ticked at first:** parts no rule covers; in "My allow rules" mode also AAOP's safe commands (that mode needs a rule for every part). Never a part with a risk of its own, such as `git push`.
  - Parts already allowed, already safe in Low risk, or matched by an Always ask rule have no checkbox. Parts AAOP cannot fully read (`sh -c`, `find -exec`, inline scripts) can be allowed exactly, with a warning (see Never automatic).
- **Dialogs** sit in the middle of the window and scroll inside when taller than it. The command palette (⌘K) stays near the top.
  - **Applies to:** This project (default) or All projects. A request outside any project can only add rules for every project.
  - **Next time:** a line says whether this exact request would then be allowed automatically, or why it would still ask: high risk, an Always ask rule, or a part still uncovered.
  - **When a rule would do nothing,** the dialog says so: automatic approval is off for the project (with a link to its settings); or the request matches an Always ask rule, which always wins. That rule is named with a **Remove this rule** button that needs a second click.
  - **Next time** says only the outcome ("allowed automatically", or why it would still ask). The command is already on the card, and the rules are in the list above.
  - **Long patterns are shortened wherever they are named:** the start, then "… (exact command, N characters)". This applies to the note on an automatic decision (Auto tab), Try a command, and the rule list (one line; the tooltip shows the first 300 characters).
  - **A whole inline script** (`python3 - <<'EOF' …`) can be allowed only exactly, script body included, and agents rarely send the same script twice. The dialog says so: **Allow once** on the card is usually the better choice.
  - **Add rule and allow** stores the rules and allows this request once. **Add rule only** stores them and leaves the request waiting.
- **When nobody answers (ADR-014, fail-closed):**
  - Each request waits as long as the task's "Auto-deny after" (default 10 minutes; 1 minute to 1 hour). The clock belongs to the permission helper; AAOP shows the time left and does not extend it.
  - **On timeout** the agent gets "Denied by AAOP: no decision was made before the approval timed out." and the command does **not** run.
    - The approval becomes `expired` (source `timeout`), and its card reads "Denied · timed out". Denials nobody answered come first among decided requests.
    - When no other request of that session is waiting, the session and its task go back to running.
  - **When AAOP is closed,** every request is denied at once ("the AAOP app is not running…"), and its card reads "Denied · AAOP was closed".
  - **What the agent does next is up to the agent.** It may try another way (which can raise a new request), skip that part, or finish and say it could not do it.
    - Its final message is not proof of success: the task still goes through verification.
    - Nothing waits for you to come back. If you will be away, add rules (or Low risk) for the commands you trust.
- **Permission mode of a session** (Mode on New task, Claude Code):

  | Mode | `--permission-mode` | What it means |
  |---|---|---|
  | **Ask me** (default) | `manual` | Claude Code allows reads itself; anything else not on the allow list asks you in AAOP. |
  | Don't ask | `dontAsk` | Anything not allowed is denied; nobody is asked. |
  | Accept edits | `acceptEdits` | File edits run without asking; other tools are denied unless allowed. |
  | Plan only | `plan` | No changes. |

  - **Sessions a plan starts:**
    - the planner only reads (Read, Grep, Glob, LS; Write, Edit and Bash are blocked), so it never asks;
    - step agents use `acceptEdits`, so shell commands and other tools still come to Approvals.
  - **Claude Code's own `auto` mode** (Claude decides by itself) and `bypassPermissions` are not offered in AAOP. With them, most calls would never reach Approvals.
  - **Not the same as Automatic approval** in Project settings. There AAOP answers requests from your rules, and each decision is recorded (Auto tab). Claude Code itself stays in Ask me.
- **Deny** opens a dialog for an optional message to the agent.

## 9c-bis. Projects list and moving around

- **Columns:** pin, Name (with a **Not Git** chip for a plain folder: one session at a time, in the folder itself), Folder (hidden when the window is narrow), **Last activity** (the latest change to one of its tasks or sessions; hover for the exact time), Tasks (with "· N active" for tasks running, verifying or waiting for you).
- **Order:** pinned projects first, the most recently pinned on top; then the others by last activity, newest first; projects with no activity last, by name. Lists that pick a project (New task, Plans) use the same order.
- **Pinning:** the star at the start of a row (yellow when pinned; shown on hover for unpinned projects) or **Pin / Unpin** on the project's header. At most **3** projects; with three pinned, unpin one first ("You can pin up to 3 projects"). Pinning does not open the project.
- **Sidebar remembers where you were:** each section (Tasks, Plans, Agent sessions, Projects…) reopens on the screen you left it on, for example the project you were looking at. Clicking the section you are already in goes back to its list. ⌘1–8 and the command palette's "Go to" behave the same. New task is not remembered: coming back to Tasks shows the list or the task you had open.

## 9d. Project settings

- **Where:** Projects → a project → **Settings** (on the project header). Five cards, each saving itself: Worktree setup, Verification presets, Observe Claude Code sessions, Sandboxed shell, Approval rules. The project page keeps tasks, worktrees and sessions.
- **Verification presets:** see section 10. Each preset **Runs** at **every step and task** (default) or at **plan milestone gates only**. Use milestone gates for slow end-to-end tests (Playwright, Maestro, Detox): plan steps skip them, and the plan branch runs them at each milestone. Tasks outside plans run every check. Keep at least one quick every-step check, or steps finish unverified.
  - If the project has no milestone-gate check, the planning agent may suggest a step "Set up end-to-end tests (suggested)"; keep or remove it in the draft. Once that step is merged, the plan page reminds you to add its command here; AAOP does not add it for you. **Approval rules:** see section 9c.

### Worktrees on the project page (ADR-013)

- **Worktrees are never removed automatically.** Each task's folder stays until you remove it; with `node_modules` one can be hundreds of MB.
- The **Worktrees** table on a project's page shows each one's **Size** and state ("2 uncommitted" when it has changes nobody committed).
- **Remove…** on a row deletes that folder. **Also delete the branch** is ticked when the branch holds nothing that its base or the plan branch does not already have; a branch with commits of its own is always kept ("N commit(s) are only on it"). With uncommitted changes the button says "Remove and lose N change(s)".
- **Merged plan steps read clean** (ADR-030): after a merge the step's branch holds what was merged, so the worktree shows no uncommitted changes and can go with its branch. Steps merged before this were fixed once when AAOP started. Cache folders (`.expo`, `__pycache__`…) never count as changes.
- **Clean up finished worktrees…** lists them all with sizes; **Also delete their branches when they hold nothing unmerged** is ticked by default. Selected for you: tasks that succeeded, were accepted or were cancelled, plan steps already merged, and nothing uncommitted. Others say why they are kept ("not accepted yet", "still running", "plan step not merged", "N uncommitted change(s)") and can only be removed one by one. The total shows what you free.
- The plan branch's own worktree is never listed: Reopen with changes needs it.
- After removal, the task's diff is no longer shown in AAOP. The row says "Removed (branch kept)" or "Removed (branch deleted)".
- **Launching a task again after its worktree was removed** creates a new worktree on its existing branch, so the agent carries on from the commits already there; a task whose branch was deleted starts from the project's current state.

### Worktree setup (ADR-013)

- **Why it exists:** each task runs in its own Git worktree, which holds only tracked files. Anything in `.gitignore` (`.env`, local config, `node_modules`) is missing there, so the app or its tests can fail ("missing DATABASE_URL").
- **Copy from the project folder:** files copied from the project folder into the worktree before the agent starts.
  - One **exact file** per line, not a pattern: there is no `*` or glob. `.env` copies only the `.env` at the project root; `.env.local` or `apps/api/.env` each need their own line.
  - Files only; a folder such as `config/` is refused ("is not a file inside the project").
  - Paths are **relative to the project root** (`.env`, `config/local.json`, `./x`). Absolute paths and `..` are refused when saving; a symlink leading outside the project is refused when copying.
  - Each file lands at the same place in the worktree (`apps/api/.env` → `<worktree>/apps/api/.env`), creating folders as needed.
  - A missing file fails the setup ("does not exist in the project") and blocks the task; it is never skipped silently.
  - Contents are never shown or logged; the setup log has names and sizes only.
  - Do not copy `node_modules`; install dependencies with a command instead.
- **Then run, in order:** an executable and its arguments, for example `npm` + `ci`. No shell: `&&`, quotes and variables do not work.
- **Time limit per command:** 15 minutes by default (1 s to 60 min). Running over counts as a failed setup.
- **When it runs:** when a task creates its worktree, on its first launch, before the agent starts. If a step fails, the task is blocked (`worktree_setup_failed`), the agent is not launched, and the log stays on the task.
- **Editing it after work has started** applies to:
  1. tasks and plan steps that have not run yet, including steps of later milestones;
  2. blocked tasks: launching a blocked task again reruns the setup, with the current steps, in its existing worktree (so: fix the setup, then launch again);
  3. tasks whose worktree was removed: the next launch creates a new worktree and runs the setup.
  - Tasks that are running or have run keep their worktree; a retry or resume does not rerun the setup.
- **Tip:** put `npm ci` (and `.env` if the project has one) in the setup. The agent then does not run it itself, and no approval is raised for its network use.

### Sandboxed shell (ADR-027)

- **What it does:** Claude Code runs its shell commands in a macOS sandbox. They can write only inside the task's worktree and the folders you list, and reach only the hosts you list. Off by default; applies to sessions started after the change.
- **What changes in Approvals:**
  - a shell command inside the sandbox is allowed automatically, even one AAOP cannot read (`$(…)`, inline scripts), whatever the automatic approval mode. History shows "it runs in the sandbox";
  - **still waits for you:** high risk (`git push`, writes outside the project, `rm -rf` on wide paths) and anything matching an Always ask rule;
  - a command that fails in the sandbox may be retried by the agent **outside** it. That request shows "Asks to run outside the sandbox" and is judged as without a sandbox (your allow rules, Low risk, otherwise you).
- **Hosts commands may reach:** one per line, `example.com` or `*.example.com`. Other hosts are refused by the sandbox without asking you; the agent sees a "403" error. Add your package registries (default `registry.npmjs.org`).
- **Folders outside the worktree commands may write:** absolute or `~/…`, such as package caches (default `~/.npm`). The whole home folder or disk is refused.
- **Not sandboxed:** Edit, Write and web tools; they follow your approval rules. Codex and Gemini are not affected.
- **Known snags:** Jest needs `--no-watchman`; simulators, Docker and tools that write elsewhere ask to run outside the sandbox.

### Observe Claude Code sessions (M6, ADR-019)

- **What it is for:** `claude` sessions you start yourself in a terminal in the project folder, outside AAOP.
- **Install…** adds hooks to `.claude/settings.local.json` after showing the exact change, and adds that file to `.git/info/exclude` so it is not committed.
- Once installed, those sessions appear under **Agent sessions** as observed sessions (tool calls, prompts, session end).
- **Limits:**
  - AAOP only observes them: it cannot stop, resume or control them, and they do not go through AAOP's Approvals.
  - When AAOP is closed the hooks do nothing and Claude Code is not slowed down.
- **Uninstall…** removes only the hooks AAOP added and keeps the rest of the file.

## 10. Good practice and common pitfalls

- **Set up the worktree early** (Projects → a project → Settings → Worktree setup): copy ignored files such as `.env` and install dependencies before agents start (section 9d).
- **Add verification presets to the project** (Projects → a project → Settings → Verification presets), for example `npm test`. Without them, steps stop at "Finished without checks", and each one must be accepted by hand from its task before it can be merged.
- **Automatic drafting runs on Claude Code only.** With Codex or Gemini, write the steps yourself.
- **Step agents run with `acceptEdits`:** they edit files without asking, and anything else, such as shell commands, goes to Approvals.
- **Closing AAOP while agents run:**
  - Agents keep running, but every tool call that needs approval is denied ("the AAOP app is not running"), so an agent may finish without running its checks. Read its last message before you press Finish.
  - When AAOP opens again, it reads the rest of each session's log, however long, and decides the session from its final result; the task then shows Your turn. A session marked "ended without an outcome AAOP could confirm" whose log still had unread output is re-read the same way on the next start.
- **Rule insights** (Project settings → Approval rules, last 14 days of this project's requests):
  - **Suggested from your approvals:** patterns you approved by hand at least 3 times that no rule covers yet ("approved by you 8×"), with **Add…** and a confirmation. Never suggested: high risk, commands AAOP cannot read, one URL, a shell function the agent defined.
  - Each allow rule shows how often it let part of a request through ("used 12× in 14 days"), or why it does nothing: **Never applies: high risk**, **Never applies: always ask wins**, **Not needed in Low risk**, **Unused one-off command**. Hover for the full reason; Remove is next to it.
- **Agent guidance** (Project settings → Approval rules, on by default): Claude Code sessions that ask AAOP for permission get a short note asking them to edit files with their own tools, keep commands plain, run checks with the project's scripts and keep git and installs separate. Fewer requests then need you. It is advice, not a rule: AAOP still judges each request. It applies to sessions started after the change. Measured on 12 Sonnet sessions: requests that reached a person fell from 14 to 5, results were the same, cost rose about 14% (the agent runs the project's checks itself before finishing). See `docs/experiments/agent-guidance-ab.md`.
- **Not missing a request:**
  - every new request shows a notification, and the Dock icon carries the number waiting;
  - a request that is still waiting about 2 minutes before it would be denied shows one more notification ("approval still waiting");
  - quitting AAOP while agents run asks first ("Quit while agents are running?"), because while AAOP is closed every request is denied. Cancel keeps it open.
- **Going away while agents run:** unanswered requests are denied after the timeout and the agent works around them. Add allow rules, or turn on Low risk for the project, for commands you trust before you leave.
- **Keep steps that run in parallel on different files** to avoid merge conflicts.
- **Merge the plan branch into `main` yourself** when the plan is done.
- **Caches are ignored for you, but keep a `.gitignore`:**
  - AAOP leaves common caches and litter (`__pycache__`, `node_modules`, `.pytest_cache`, `.DS_Store`…) out of fingerprints and plan merges (ADR-023), so a check that writes a cache still counts.
  - Build outputs such as `dist/` are not on that list; ignore them in the project's `.gitignore`.
  - Projects AAOP creates start with one.
- **Release builds always use the real app data.** The `AAOP_DATA_DIR` override works only in debug builds.

## 11. Deferred and planned

- **What comes next** is in `docs/roadmap/next-phase.md`: its Baseline corrections list the order of work and what was carried over.

- **Codex and Gemini** are experimental: not yet verified with a live run (no accounts), and no resume from AAOP.
- **Still deferred by design:**
  - automatic merging;
  - agent-to-agent messaging.
