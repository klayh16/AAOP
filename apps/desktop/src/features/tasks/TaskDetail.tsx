import * as Tabs from "@radix-ui/react-tabs";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { useApp } from "../../app/store";
import { ConfirmDialog } from "../../components/aaop/ConfirmDialog";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { Card, KeyValues, ListBox } from "../../components/aaop/Layout";
import { SessionRow } from "../../components/aaop/Rows";
import { StatusBadge } from "../../components/aaop/Status";
import { TimelineBox } from "../../components/aaop/Timeline";
import {
  canStop,
  describeError,
  dismissStall,
  markStalled,
  setStallAfter,
  getTaskSetupLog,
  interruptSession,
  launchSession,
  removeTaskWorktree,
  type ApiError,
  type TaskListItem,
} from "../../lib/api";
import { clock, homePath, shortId } from "../../lib/format";
import {
  useActivity,
  useSession,
  useSessions,
  useVerification,
  useTask,
  useTaskDiff,
  useTaskEvents,
} from "../../lib/queries";
import { LAUNCHABLE_TASK_STATUSES, includes } from "../../lib/status";
import { providerName } from "../../lib/providers";
import { AcceptDialog } from "./AcceptDialog";
import { CheckpointPanel } from "./CheckpointPanel";
import { CloseAfterCheckDialog } from "./CloseAfterCheckDialog";
import { LaunchAgainDialog } from "./LaunchAgainDialog";
import { PlanStepLine, useStepPlace } from "../plans/PlanStepLine";
import { YourTurn } from "./YourTurn";
import { DiffView } from "./DiffView";
import { VerificationPanel, canRunVerification, useRunVerification } from "./VerificationPanel";

export function TaskDetail({ taskId }: { taskId: string }) {
  const task = useTask(taskId);
  if (!task.data) {
    return (
      <div className="p-6">
        <QueryState query={task} what="the task" />
      </div>
    );
  }
  return <TaskBody task={task.data} />;
}

function TaskBody({ task }: { task: TaskListItem }) {
  const [tab, setTab] = useState("overview");
  const diff = useTaskDiff(task.id, Boolean(task.worktreePath) && !task.worktreeRemovedAt);
  const changeCount = diff.data?.files.length;
  return (
    <>
      <TaskHeader task={task} />
      <Tabs.Root value={tab} onValueChange={setTab} className="flex min-h-0 flex-1 flex-col">
        <Tabs.List
          aria-label="Task sections"
          className="flex flex-none gap-1 overflow-x-auto border-b border-line px-6 py-2"
        >
          <Tabs.Trigger value="overview" className="ao-tab">
            Overview
          </Tabs.Trigger>
          <Tabs.Trigger value="sessions" className="ao-tab">
            Sessions · {task.sessionCount}
          </Tabs.Trigger>
          <Tabs.Trigger value="activity" className="ao-tab">
            Activity
          </Tabs.Trigger>
          <Tabs.Trigger value="changes" className="ao-tab">
            Changes
            {changeCount !== undefined
              ? ` · ${changeCount} ${changeCount === 1 ? "file" : "files"}`
              : ""}
          </Tabs.Trigger>
          <Tabs.Trigger value="verification" className="ao-tab">
            Verification
          </Tabs.Trigger>
          <Tabs.Trigger value="checkpoint" className="ao-tab">
            Checkpoint
          </Tabs.Trigger>
        </Tabs.List>
        <div className="min-h-0 flex-1 overflow-auto">
          <Tabs.Content value="overview" className="flex max-w-[760px] flex-col gap-6 p-6">
            <Contract task={task} />
            <Worktree task={task} />
            <StallSetting task={task} />
          </Tabs.Content>
          <Tabs.Content value="sessions" className="p-6">
            <TaskSessions task={task} />
          </Tabs.Content>
          <Tabs.Content value="activity" className="flex max-w-[900px] flex-col gap-6 p-6">
            <TaskActivity task={task} />
          </Tabs.Content>
          <Tabs.Content value="changes" className="p-6">
            <Changes task={task} diff={diff} />
          </Tabs.Content>
          <Tabs.Content value="verification" className="p-6">
            <VerificationPanel task={task} />
          </Tabs.Content>
          <Tabs.Content value="checkpoint" className="p-6">
            <CheckpointPanel task={task} />
          </Tabs.Content>
        </div>
      </Tabs.Root>
    </>
  );
}

function TaskHeader({ task }: { task: TaskListItem }) {
  const client = useQueryClient();
  const primary = useSession(task.primarySession?.id);
  const verification = useVerification(task.id);
  const runChecks = useRunVerification(task.id);
  const [accepting, setAccepting] = useState(false);
  const canRun = canRunVerification(task, verification.data);
  // R runs the checks when they can run (design: Tasks).
  useEffect(() => {
    if (!canRun) return;
    const onKey = (e: KeyboardEvent) => {
      const t = e.target;
      const typing =
        t instanceof HTMLElement &&
        (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName));
      if (!typing && !e.metaKey && !e.ctrlKey && !e.altKey && e.key.toLowerCase() === "r") {
        e.preventDefault();
        runChecks.mutate();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [canRun, runChecks]);
  const [error, setError] = useState<string | null>(null);
  const place = useStepPlace(task.id);
  // A pending plan step starts when its plan reaches it (ADR-022).
  const launchable =
    includes(LAUNCHABLE_TASK_STATUSES, task.status) && place?.step.status !== "pending";
  const relaunch = task.status !== "ready";
  const budgetLeft = task.budgetMaxAttempts === null || task.attemptsUsed < task.budgetMaxAttempts;
  const launch = useMutation({
    meta: { success: "Agent launched" },
    mutationFn: () => {
      if (!task.projectId) throw new Error("The task has no project.");
      return launchSession({ projectId: task.projectId, taskId: task.id });
    },
    onMutate: () => setError(null),
    onError: (e) => setError(describeError(e)),
    onSettled: () => void client.invalidateQueries(),
  });
  const stop = useMutation({
    meta: { success: "Stop requested" },
    mutationFn: (sessionId: string) => interruptSession(sessionId),
    onError: (e) => setError(describeError(e)),
    onSettled: () => void client.invalidateQueries(),
  });
  const stoppable = primary.data && canStop(primary.data) ? primary.data : null;
  const [relaunching, setRelaunching] = useState(false);
  const [closing, setClosing] = useState(false);
  // AAOP could not confirm the outcome: the user may close the task after checking (TDS §12.1).
  const closable =
    task.status === "running" &&
    primary.data !== undefined &&
    ["unknown", "completed", "failed", "interrupted"].includes(primary.data.status);
  const stallAction = useMutation({
    mutationFn: (kind: "mark" | "dismiss") =>
      kind === "mark" ? markStalled(task.id) : dismissStall(task.id),
    onError: (e) => setError(describeError(e)),
    onSettled: () => void client.invalidateQueries(),
  });

  return (
    <header className="flex flex-none flex-col gap-2 border-b border-line px-6 pb-3 pt-4">
      <div className="flex flex-wrap items-center gap-2">
        <span className="mono-small text-ink-faint">{shortId(task.id)}</span>
        <StatusBadge status={task.status} reason={task.statusReason} prominent />
        <div className="flex-1" />
        {stoppable ? (
          <Button
            size="sm"
            variant="danger"
            disabled={stop.isPending}
            onClick={() => stop.mutate(stoppable.id)}
          >
            {stop.isPending ? "Stopping…" : "Stop session"}
          </Button>
        ) : null}
        {canRunVerification(task, verification.data) ? (
          <Button
            size="sm"
            kbd="R"
            disabled={runChecks.isPending}
            onClick={() => runChecks.mutate()}
          >
            Run verification
          </Button>
        ) : null}
        {task.status === "completed_unverified" ? (
          <Button size="sm" variant="ghost" onClick={() => setAccepting(true)}>
            Accept manually…
          </Button>
        ) : null}
        {launchable && task.projectId ? (
          <Button
            size="sm"
            variant="primary"
            disabled={launch.isPending || !budgetLeft}
            title={budgetLeft ? undefined : "All launch attempts are used"}
            onClick={() => (relaunch ? setRelaunching(true) : launch.mutate())}
          >
            {launch.isPending ? "Preparing worktree…" : relaunch ? "Launch again…" : "Launch"}
          </Button>
        ) : null}
      </div>
      <h2 className="title m-0">{task.title}</h2>
      {place ? <PlanStepLine place={place} /> : null}
      <div className="small flex flex-wrap gap-4 text-ink-muted">
        <span>{task.projectName ?? "No project"}</span>
        <span>{providerName(task.provider)}</span>
        {task.branchName ? <span className="mono-small">{task.branchName}</span> : null}
        {task.baseRef ? (
          <span className="mono-small text-ink-faint">base {task.baseRef.slice(0, 7)}</span>
        ) : null}
        <span>
          Attempt {task.attemptsUsed}
          {task.budgetMaxAttempts !== null ? ` of ${task.budgetMaxAttempts}` : ""}
        </span>
      </div>
      {task.status === "waiting_for_input" ? <YourTurn task={task} place={place} /> : null}
      {closable ? (
        <div className="ao-banner" role="status">
          <span className="flex-1">
            The session ended without an outcome AAOP could confirm. Check the log and the worktree.
          </span>
          <Button size="sm" variant="danger" onClick={() => setClosing(true)}>
            Mark failed after checking…
          </Button>
        </div>
      ) : null}
      {task.stallSuggestedAt ? (
        <div className="ao-banner" role="status">
          <StatusBadge status="stalled" label="Stall suggested" />
          <span className="small flex-1">
            {task.stallReason === "repeat"
              ? "The agent made the same tool call three times in a row."
              : `No provider event for ${Math.round(task.stallAfterSeconds / 60)} minutes while the process is alive.`}{" "}
            Nothing changes unless you decide.
          </span>
          <Button
            size="sm"
            disabled={stallAction.isPending}
            onClick={() => stallAction.mutate("mark")}
          >
            Mark stalled
          </Button>
          <Button
            size="sm"
            variant="ghost"
            disabled={stallAction.isPending}
            onClick={() => stallAction.mutate("dismiss")}
          >
            Dismiss
          </Button>
        </div>
      ) : null}
      {task.statusReason ? (
        <p className="small m-0 text-ink-muted">
          {task.status === "accepted_manual"
            ? `Accepted without automatic evidence: ${task.statusReason}`
            : task.statusReason}
        </p>
      ) : null}
      {error ? (
        <p role="alert" className="small m-0 text-failed">
          {error}
        </p>
      ) : null}
      {runChecks.isError ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(runChecks.error)}
        </p>
      ) : null}
      <AcceptDialog taskId={task.id} open={accepting} onOpenChange={setAccepting} />
      {relaunching ? (
        <LaunchAgainDialog task={task} previous={primary.data} open onOpenChange={setRelaunching} />
      ) : null}
      <CloseAfterCheckDialog taskId={task.id} open={closing} onOpenChange={setClosing} />
    </header>
  );
}

/** The contract is always visible, including while the task runs (TDS §13.4). */
function Contract({ task }: { task: TaskListItem }) {
  const policy = task.permissionPolicy;
  return (
    <section aria-label="Contract" className="flex min-w-0 flex-col gap-4">
      <div className="flex items-center gap-2">
        <h3 className="heading m-0">Contract</h3>
        <span className="small text-ink-faint">
          v{task.requirementsVersion} · the agent cannot change it
        </span>
      </div>
      <div className="flex flex-col gap-1">
        <span className="label text-ink-faint">Objective</span>
        <p className="body m-0 whitespace-pre-wrap">
          {task.objective || <span className="text-ink-faint">Not written yet</span>}
        </p>
      </div>
      {task.description ? (
        <div className="flex flex-col gap-1">
          <span className="label text-ink-faint">Context</span>
          <p className="body m-0 whitespace-pre-wrap text-ink-muted">{task.description}</p>
        </div>
      ) : null}
      {task.constraints.length > 0 ? (
        <div className="flex flex-col gap-1">
          <span className="label text-ink-faint">Constraints</span>
          <ul className="body m-0 list-disc pl-[18px] text-ink-muted">
            {task.constraints.map((c) => (
              <li key={c}>{c}</li>
            ))}
          </ul>
        </div>
      ) : null}
      {task.acceptanceCriteria.length > 0 ? (
        <div className="flex flex-col gap-1">
          <span className="label text-ink-faint">Acceptance criteria</span>
          <div
            className="body grid items-center gap-x-3 gap-y-2"
            style={{ gridTemplateColumns: "44px minmax(0,1fr) auto" }}
          >
            {task.acceptanceCriteria.map((a) => (
              <div key={a.id} className="contents">
                <span className="mono-small text-ink-faint">{a.id}</span>
                <span>{a.description}</span>
                <span className="ao-chip">
                  {a.verification === "manual"
                    ? "Manual"
                    : a.verification === "command"
                      ? "Command"
                      : "Manual or command"}
                </span>
              </div>
            ))}
          </div>
        </div>
      ) : null}
      <div className="flex flex-col gap-1">
        <span className="label text-ink-faint">Permissions</span>
        <KeyValues
          items={[
            ["Mode", policy.mode ?? "dontAsk (default): anything not allowed is denied"],
            ["Always allowed", policy.allowedTools.length ? policy.allowedTools.join(", ") : "—"],
            [
              "Always denied",
              policy.disallowedTools.length ? policy.disallowedTools.join(", ") : "—",
            ],
          ]}
        />
      </div>
    </section>
  );
}

function Worktree({ task }: { task: TaskListItem }) {
  const client = useQueryClient();
  const [confirm, setConfirm] = useState<"none" | "remove" | "force">("none");
  const [error, setError] = useState<string | null>(null);
  const log = useQuery({
    queryKey: ["setup-log", task.id, task.updatedAt],
    queryFn: () => getTaskSetupLog(task.id),
    enabled: Boolean(task.worktreeSetupLogPath),
  });
  const [dropBranch, setDropBranch] = useState(true);
  const remove = useMutation({
    meta: { success: "Worktree removed" },
    mutationFn: (force: boolean) => removeTaskWorktree(task.id, force, dropBranch),
    onSuccess: () => {
      setConfirm("none");
      void client.invalidateQueries();
    },
    onError: (e) => {
      if ((e as Partial<ApiError>).code === "worktree_dirty") {
        setConfirm("force");
        setError(describeError(e));
      } else {
        setConfirm("none");
        setError(describeError(e));
      }
    },
  });
  if (!task.worktreePath && !task.worktreeSetupLogPath) {
    return (
      <Card label="Worktree">
        <h3 className="heading m-0">Worktree</h3>
        <p className="small m-0 text-ink-muted">
          Created on the first launch in a Git project: a branch from the current HEAD, checked out
          in its own folder. Projects that are not Git repositories run in place, one session at a
          time.
        </p>
      </Card>
    );
  }
  const active = includes(
    ["queued", "running", "waiting_for_input", "waiting_for_approval", "verifying"],
    task.status,
  );
  return (
    <Card label="Worktree">
      <div className="flex items-center gap-2">
        <h3 className="heading m-0">Worktree</h3>
        {task.worktreeRemovedAt ? (
          <StatusBadge status="cancelled" label="Removed · branch kept" plain />
        ) : null}
        <div className="flex-1" />
        {task.worktreePath && !task.worktreeRemovedAt ? (
          <Button
            size="sm"
            variant="ghost"
            disabled={active || remove.isPending}
            title={active ? "Stop the task first" : undefined}
            onClick={() => {
              setError(null);
              setConfirm("remove");
            }}
          >
            Remove worktree…
          </Button>
        ) : null}
      </div>
      <KeyValues
        items={[
          [
            "Branch",
            <span key="b" className="mono-small">
              {task.branchName ?? "—"}
            </span>,
          ],
          [
            "Base",
            <span key="r" className="mono-small">
              {task.baseRef ?? "—"}
            </span>,
          ],
          [
            "Folder",
            <span key="p" className="mono-small">
              {homePath(task.worktreePath)}
            </span>,
          ],
        ]}
      />
      {error ? (
        <p role="alert" className="small m-0 text-failed">
          {error}
        </p>
      ) : null}
      {log.data ? (
        <details className="ao-raw" open={task.status === "blocked"}>
          <summary>Setup log</summary>
          <pre className="ao-code mt-2 max-h-[260px] overflow-auto">{log.data}</pre>
        </details>
      ) : null}
      <ConfirmDialog
        open={confirm === "remove"}
        onOpenChange={(o) => setConfirm(o ? "remove" : "none")}
        title="Remove this worktree?"
        body={
          <div className="flex flex-col gap-2">
            <span>The folder {homePath(task.worktreePath)} is deleted.</span>
            <label className="flex items-start gap-2">
              <input
                type="checkbox"
                className="mt-1"
                checked={dropBranch}
                onChange={(e) => setDropBranch(e.target.checked)}
              />
              <span>
                Also delete the branch <span className="mono-small">{task.branchName}</span> if
                nothing on it is missing from its base or the plan branch. A branch with commits of
                its own is always kept.
              </span>
            </label>
          </div>
        }
        confirmLabel="Remove worktree"
        busy={remove.isPending}
        onConfirm={() => remove.mutate(false)}
      />
      <ConfirmDialog
        open={confirm === "force"}
        onOpenChange={(o) => setConfirm(o ? "force" : "none")}
        title="Discard uncommitted changes?"
        body="The worktree has changes that are not committed. Removing it deletes them permanently. A branch with commits of its own is kept."
        confirmLabel="Discard and remove"
        danger
        busy={remove.isPending}
        onConfirm={() => remove.mutate(true)}
      />
    </Card>
  );
}

function TaskSessions({ task }: { task: TaskListItem }) {
  const navigate = useApp((s) => s.navigate);
  const sessions = useSessions({ taskId: task.id });
  if (!sessions.data) return <QueryState query={sessions} what="sessions" />;
  if (sessions.data.length === 0) {
    return (
      <EmptyState
        title="No sessions yet"
        body={`Launch the task to start ${providerName(task.provider)} in its worktree.`}
      />
    );
  }
  // Turns in the order they started (ADR-021); the list itself shows the newest first.
  const order = [...sessions.data]
    .sort((a, b) => a.createdAt.localeCompare(b.createdAt))
    .map((s) => s.id);
  return (
    <ListBox label="Task sessions">
      {sessions.data.map((s) => (
        <SessionRow
          key={s.id}
          session={s}
          turn={order.indexOf(s.id) + 1}
          compact
          onOpen={() => navigate({ name: "sessions", sessionId: s.id, tab: "all" })}
        />
      ))}
    </ListBox>
  );
}

function TaskActivity({ task }: { task: TaskListItem }) {
  const events = useTaskEvents(task.id);
  const agent = useActivity({ taskId: task.id });
  return (
    <>
      <section className="flex flex-col gap-2">
        <h3 className="heading m-0">Task history</h3>
        {events.data ? (
          <div className="rounded-lg border border-line bg-bg-100 px-4 py-2">
            {events.data.map((e) => (
              <div key={e.id} className="ao-tl">
                <div className="ao-tl-time">{clock(e.occurredAt)}</div>
                <div className="ao-tl-dot">
                  <StatusBadge
                    status={typeof e.payload.to === "string" ? e.payload.to : "idle"}
                    iconOnly
                    plain
                  />
                </div>
                <div className="ao-tl-body">
                  <div>
                    {e.eventType}
                    {typeof e.payload.to === "string" ? ` → ${e.payload.to}` : ""}
                    {typeof e.payload.note === "string" && e.payload.note
                      ? ` · ${e.payload.note}`
                      : ""}
                  </div>
                </div>
              </div>
            ))}
          </div>
        ) : (
          <QueryState query={events} what="task history" />
        )}
      </section>
      <section className="flex flex-col gap-2">
        <h3 className="heading m-0">Agent events</h3>
        {agent.data ? (
          agent.data.length === 0 ? (
            <p className="small m-0 text-ink-faint">No agent events yet.</p>
          ) : (
            <TimelineBox events={agent.data} showRaw newestFirst />
          )
        ) : (
          <QueryState query={agent} what="agent events" />
        )}
      </section>
    </>
  );
}

function Changes({ task, diff }: { task: TaskListItem; diff: ReturnType<typeof useTaskDiff> }) {
  if (!task.worktreePath) {
    return (
      <EmptyState
        title="No changes to show"
        body="Changes are tracked for tasks launched in a Git project, against the commit their worktree started from."
      />
    );
  }
  if (task.worktreeRemovedAt) {
    return (
      <EmptyState
        title="The worktree was removed"
        body={`Its branch ${task.branchName ?? ""} is kept.`}
      />
    );
  }
  if (!diff.data) return <QueryState query={diff} what="changes" />;
  return <DiffView diff={diff.data} />;
}

/** How long the task may be silent before AAOP suggests a stall (TDS §6.1). */
export function StallSetting({ task }: { task: TaskListItem }) {
  const client = useQueryClient();
  const current = Math.round(task.stallAfterSeconds / 60);
  const [minutes, setMinutes] = useState(String(current));
  const value = Number(minutes);
  const valid = Number.isInteger(value) && value >= 1 && value <= 1440;
  const save = useMutation({
    meta: { success: "Saved" },
    mutationFn: () => setStallAfter(task.id, value * 60),
    onSettled: () => void client.invalidateQueries(),
  });
  return (
    <section aria-label="Stall suggestion" className="flex flex-col gap-2">
      <h3 className="heading m-0">Stall suggestion</h3>
      <div className="small flex flex-wrap items-center gap-2 text-ink-muted">
        <label htmlFor="stall-minutes">Suggest a stall after</label>
        <input
          id="stall-minutes"
          className="ao-field"
          style={{ width: 72 }}
          inputMode="numeric"
          value={minutes}
          onChange={(e) => setMinutes(e.target.value)}
        />
        <span>
          minutes without provider events, or after the same tool call three times in a row.
        </span>
        <Button
          size="sm"
          disabled={!valid || value === current || save.isPending}
          onClick={() => save.mutate()}
        >
          Save
        </Button>
      </div>
      {!valid ? <p className="small m-0 text-failed">Between 1 and 1440 minutes.</p> : null}
      {save.isError ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(save.error)}
        </p>
      ) : null}
      <p className="small m-0 text-ink-faint">
        AAOP only suggests; you decide whether the task is stalled.
      </p>
    </section>
  );
}
