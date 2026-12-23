import { providerName } from "../../lib/providers";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { useApp } from "../../app/store";
import { ActionBar, type Action } from "../../components/aaop/ActionBar";
import { Chip, Segmented } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { Card, KeyValues } from "../../components/aaop/Layout";
import { LogViewer } from "../../components/aaop/LogViewer";
import { StatusBadge } from "../../components/aaop/Status";
import { TimelineBox } from "../../components/aaop/Timeline";
import {
  canStop,
  describeError,
  interruptSession,
  type AgentEvent,
  type SessionListItem,
  type TimelineQuery,
} from "../../lib/api";
import { clock, duration, homePath } from "../../lib/format";
import { useApprovals, useSession, useSessionEventsPage } from "../../lib/queries";
import { Pager } from "../../components/aaop/Pager";
import { approvalInput, remaining, useNow } from "../../components/aaop/ApprovalCard";
import { ACTIVE_SESSION_STATUSES, includes } from "../../lib/status";

type TimelineFilter = "all" | "tools" | "messages" | "app" | "hooks";

/** Timeline events per page. */
export const TIMELINE_PAGE = 50;

export function matchesFilter(event: AgentEvent, filter: TimelineFilter, managed = true): boolean {
  switch (filter) {
    case "all":
      // A managed session's hook events repeat what its own stream says; see "Hooks".
      return event.source !== "hook" || !managed;
    case "hooks":
      return event.source === "hook";
    case "tools":
      return event.eventType.startsWith("tool.");
    case "messages":
      return event.eventType.startsWith("assistant.");
    case "app":
      return event.source === "app" || event.source === "recovery";
  }
}

/** A session's status reason in plain words; the provider's own phrases need context. */
export function describeSessionReason(status: string, reason: string): string {
  if (status === "completed" && reason === "provider reported success") {
    return "The agent's run ended normally (its CLI reported success). This is not proof the work is right; the task's checks are.";
  }
  return reason;
}

/** The session's own controls, built from its capability snapshot (TDS §7.9). */
export function sessionActions(
  session: SessionListItem,
  stop: () => void,
  stopping: boolean,
): Action[] {
  const caps = session.capabilitiesSnapshot;
  const live = includes(ACTIVE_SESSION_STATUSES, session.status);
  const actions: Action[] = [];
  if (session.controlMode !== "owned_process") {
    actions.push({
      label: "Stop",
      onRun: stop,
      supported: false,
      reason: "observed only; AAOP did not start it",
    });
    return actions;
  }
  if (live) {
    actions.push({
      title:
        caps.send_message_to_running_session !== "supported"
          ? "Stops the agent's run. Instructions cannot be sent while it runs (headless runs take no input)."
          : undefined,
      label: stopping || session.status === "interrupting" ? "Stopping…" : "Stop",
      onRun: stop,
      variant: "danger",
      busy: stopping || session.status === "interrupting",
      supported: canStop(session) || session.status === "interrupting",
      reason:
        caps.interrupt_managed_process === "supported"
          ? "the process is not recorded yet"
          : "not supported by this provider",
    });
  }
  return actions;
}

export function SessionDetail({ sessionId }: { sessionId: string }) {
  const session = useSession(sessionId);
  if (!session.data) {
    return (
      <div className="p-6">
        <QueryState query={session} what="the session" />
      </div>
    );
  }
  return <SessionBody session={session.data} />;
}

function SessionBody({ session }: { session: SessionListItem }) {
  const navigate = useApp((s) => s.navigate);
  const client = useQueryClient();
  const [filter, setFilterState] = useState<TimelineFilter>("all");
  const [page, setPage] = useState(0);
  const [seenTotal, setSeenTotal] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const stop = useMutation({
    meta: { success: "Stop requested" },
    mutationFn: () => interruptSession(session.id),
    onMutate: () => setError(null),
    onError: (e) => setError(describeError(e)),
    onSettled: () => void client.invalidateQueries(),
  });
  const live = includes(ACTIVE_SESSION_STATUSES, session.status);
  const observed = session.origin !== "managed";
  const query: TimelineQuery = filter === "all" && observed ? "all_with_hooks" : filter;
  const events = useSessionEventsPage(session.id, query, page, TIMELINE_PAGE);
  const hooks = useSessionEventsPage(session.id, "hooks", 0, 1);
  const hasHooks = (hooks.data?.total ?? 0) > 0;
  const total = events.data?.total ?? 0;
  const shown = events.data?.events ?? [];
  // On an older page, new events do not move the list; say how many arrived.
  const arrived = page > 0 && seenTotal !== null ? Math.max(0, total - seenTotal) : 0;
  const setFilter = (next: TimelineFilter) => {
    setFilterState(next);
    setPage(0);
    setSeenTotal(null);
  };
  const goTo = (next: number) => {
    setPage(next);
    setSeenTotal(next > 0 ? (seenTotal ?? total) : null);
  };
  const usage = session.usage as {
    estimated_cost_usd?: number | null;
    num_turns?: number | null;
  } | null;

  return (
    <>
      <header className="flex flex-none flex-col gap-2 border-b border-line px-6 pb-3 pt-4">
        <div className="small flex gap-2 text-ink-faint">
          <button type="button" className="ao-link" onClick={() => navigate({ name: "sessions" })}>
            Agent sessions
          </button>
          {session.taskId ? (
            <>
              <span>/</span>
              <button
                type="button"
                className="ao-link"
                onClick={() =>
                  navigate({ name: "tasks", taskId: session.taskId ?? "", tab: "all" })
                }
              >
                {session.taskTitle}
              </button>
            </>
          ) : null}
        </div>
        <div className="flex items-start gap-3">
          <h1 className="title m-0 min-w-0 flex-1 break-words">
            {session.title ?? "Untitled session"}
          </h1>
          <ActionBar actions={sessionActions(session, () => stop.mutate(), stop.isPending)} />
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <StatusBadge status={session.status} reason={session.statusReason} prominent />
          <Chip>{providerName(session.provider)}</Chip>
          <Chip>{session.origin === "managed" ? "Managed" : "Observed"}</Chip>
          {session.taskId ? null : <Chip title="Not linked to a task">Unassigned</Chip>}
          {session.modelName ? <Chip>{session.modelName}</Chip> : null}
          {session.resumedFromSessionId ? (
            <button
              type="button"
              className="ao-chip"
              title="This session continues that session's conversation"
              onClick={() =>
                navigate({ name: "sessions", sessionId: session.resumedFromSessionId ?? "" })
              }
            >
              Resumed from previous session
            </button>
          ) : null}
        </div>
        {session.statusReason ? (
          <p className="small m-0 text-ink-muted">
            {describeSessionReason(session.status, session.statusReason)}
          </p>
        ) : null}
        {error ? (
          <p role="alert" className="small m-0 text-failed">
            {error}
          </p>
        ) : null}
      </header>
      {session.status === "waiting_for_approval" ? <PausedBanner sessionId={session.id} /> : null}
      {session.status === "unknown" ? (
        <div className="mx-6 mt-4">
          <EmptyState
            kind="stale"
            title={
              observed
                ? "No hook events for 10 minutes in the middle of a turn. AAOP cannot see the process, so it does not know whether the session is still working."
                : "AAOP could not confirm how this session ended. Its outcome is unknown until you check its log and worktree."
            }
          />
        </div>
      ) : null}
      <div className="min-h-0 flex-1 overflow-auto">
        <div
          className="grid items-start gap-6 px-6 pb-6 pt-4"
          style={{ gridTemplateColumns: "minmax(0,1.1fr) minmax(0,1fr)" }}
        >
          <section aria-label="Timeline" className="flex min-w-0 flex-col gap-2">
            <div className="flex items-center gap-2">
              <h2 className="heading m-0">Timeline</h2>
              <span className="small text-ink-faint">
                {live ? "Live · " : ""}
                {total} events · newest first
              </span>
              <div className="flex-1" />
              <Segmented
                label="Event filter"
                value={filter}
                onChange={setFilter}
                options={[
                  { value: "all", label: "All" },
                  { value: "tools", label: "Tools" },
                  { value: "messages", label: "Messages" },
                  { value: "app", label: "App" },
                  ...(hasHooks && !observed ? [{ value: "hooks" as const, label: "Hooks" }] : []),
                ]}
              />
            </div>
            {arrived > 0 ? (
              <button type="button" className="ao-banner text-left" onClick={() => goTo(0)}>
                {arrived} new event{arrived === 1 ? "" : "s"} · Show newest
              </button>
            ) : null}
            {events.data ? (
              shown.length ? (
                <>
                  <Pager
                    page={page}
                    pageSize={TIMELINE_PAGE}
                    total={total}
                    onPage={goTo}
                    newer="Newer"
                    older="Older"
                  />
                  <TimelineBox events={shown} showRaw newestFirst />
                  <Pager
                    page={page}
                    pageSize={TIMELINE_PAGE}
                    total={total}
                    onPage={goTo}
                    newer="Newer"
                    older="Older"
                  />
                </>
              ) : (
                <p className="small m-0 text-ink-faint">
                  No events{filter === "all" ? " yet" : " of this kind"}.
                </p>
              )
            ) : (
              <QueryState query={events} what="events" />
            )}
          </section>
          <section className="flex min-w-0 flex-col gap-4">
            {observed ? (
              <Card label="Observed session" className="gap-2">
                <h2 className="heading m-0">Observed through hooks</h2>
                <p className="small m-0 text-ink-muted">
                  This session was started outside AAOP. AAOP sees what Claude Code's hooks report
                  (prompts, tool calls, turn and session end) and cannot stop, resume or send it
                  instructions. The full conversation is in Claude Code's transcript.
                </p>
                <KeyValues
                  items={[
                    [
                      "Transcript",
                      <span key="t" className="mono-small break-all">
                        {homePath(session.transcriptPath) || "—"}
                      </span>,
                    ],
                    ["Last event", <span key="l">{clock(session.lastActivityAt)}</span>],
                  ]}
                />
              </Card>
            ) : (
              <div className="flex flex-col gap-2">
                <h2 className="heading m-0">Log</h2>
                <LogViewer
                  sessionId={session.id}
                  stdoutPath={session.stdoutLogPath}
                  stdoutOffset={session.stdoutOffset}
                  stderrOffset={session.stderrOffset}
                  live={live}
                />
              </div>
            )}
            <Card label="Diagnostics" className="gap-2">
              <h2 className="heading m-0">Diagnostics</h2>
              <KeyValues
                items={[
                  [
                    "Provider session",
                    <span key="p" className="mono-small">
                      {session.providerSessionId ?? "—"}
                    </span>,
                  ],
                  [
                    "Process",
                    <span key="pr" className="mono-small">
                      {observed
                        ? "not owned by AAOP"
                        : session.processId
                          ? `pid ${session.processId} · pgid ${session.processGroupId ?? "—"} · started ${clock(session.processStartedAt)}`
                          : "not recorded"}
                    </span>,
                  ],
                  [
                    "Working folder",
                    <span key="w" className="mono-small">
                      {homePath(session.workingDirectory)}
                    </span>,
                  ],
                  ...(observed
                    ? []
                    : ([
                        [
                          "Log offsets",
                          <span key="o" className="mono-small">
                            stdout {session.stdoutOffset} · stderr {session.stderrOffset}
                          </span>,
                        ],
                      ] as [string, ReactNode][])),
                  [
                    "Permissions",
                    observed
                      ? "Claude Code's own prompts; not routed through AAOP"
                      : session.permissionBridge === "aaop_mcp"
                        ? "Asks in AAOP Approvals (permission bridge)"
                        : session.permissionBridge === "static"
                          ? "Static policy (no prompts)"
                          : "None",
                  ],
                  [
                    "Instructions while running",
                    session.capabilitiesSnapshot.send_message_to_running_session === "supported"
                      ? "Supported"
                      : "Not supported: headless runs take no input; send a follow-up after the turn",
                  ],
                  ["Duration", duration(session.startedAt ?? session.createdAt, session.endedAt)],
                  ...(observed
                    ? []
                    : ([
                        ["Exit code", session.exitCode ?? (session.endedAt ? "unknown" : "—")],
                        [
                          "Estimated cost",
                          usage?.estimated_cost_usd !== undefined &&
                          usage.estimated_cost_usd !== null
                            ? `$${usage.estimated_cost_usd.toFixed(2)} provider-reported estimate`
                            : "reported at the end of the run",
                        ],
                      ] as [string, ReactNode][])),
                  [
                    "Survives quit",
                    session.controlMode === "owned_process"
                      ? "Yes: detached, AAOP re-attaches on start"
                      : "Not controlled by AAOP",
                  ],
                ]}
              />
            </Card>
          </section>
        </div>
      </div>
    </>
  );
}

/** The agent is paused on a permission request (design: Session detail). */
function PausedBanner({ sessionId }: { sessionId: string }) {
  const navigate = useApp((s) => s.navigate);
  const pending = useApprovals({ sessionId, statuses: ["pending"] });
  const now = useNow();
  const first = pending.data?.[0];
  if (!first) return null;
  const input = approvalInput(first).split("\n")[0] ?? "";
  return (
    <div
      role="status"
      className="mx-6 mt-4 flex items-center gap-3 rounded-md px-3 py-2"
      style={{ background: "var(--status-approval-soft)" }}
    >
      <StatusBadge status="waiting_for_approval" iconOnly plain />
      <span className="body min-w-0 truncate" style={{ color: "var(--status-approval)" }}>
        Paused: the agent wants to use {first.toolName ?? "a tool"}
        {input ? <span className="mono"> {input}</span> : null}. {remaining(first.timeoutAt, now)}{" "}
        left.
      </span>
      <div className="flex-1" />
      <button
        type="button"
        className="ao-btn ao-btn-sm"
        onClick={() => navigate({ name: "approvals" })}
      >
        Review request
      </button>
    </div>
  );
}
