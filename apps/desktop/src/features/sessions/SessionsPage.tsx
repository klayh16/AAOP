import { useApp, type SessionListTab } from "../../app/store";
import { Segmented } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { PageHeader, Spacer, Title } from "../../components/aaop/Layout";
import { SESSION_COLUMNS, SessionRow } from "../../components/aaop/Rows";
import type { SessionListItem } from "../../lib/api";
import { useEffect, useRef, useState } from "react";
import { Pager } from "../../components/aaop/Pager";
import { useProjects, useSessions } from "../../lib/queries";
import { ACTIVE_SESSION_STATUSES, includes } from "../../lib/status";
import { SessionDetail } from "./SessionDetail";

export function filterSessions(
  sessions: SessionListItem[],
  tab: SessionListTab,
): SessionListItem[] {
  switch (tab) {
    case "active":
      return sessions.filter((s) => includes(ACTIVE_SESSION_STATUSES, s.status));
    case "attention":
      return sessions.filter((s) => s.status === "failed" || s.status === "unknown");
    case "all":
      return sessions;
  }
}

export function SessionsPage({
  sessionId,
  tab,
}: {
  sessionId: string | undefined;
  tab: SessionListTab;
}) {
  if (sessionId) return <SessionDetail sessionId={sessionId} />;
  return <SessionList tab={tab} />;
}

/** Rows that fit the list's height (at least `MIN_ROWS`), measured as the window resizes. */
const MIN_ROWS = 10;
const ROW_PX = 48;

function useRowsThatFit<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [rows, setRows] = useState(MIN_ROWS);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const row = el.querySelector<HTMLElement>(".ao-session-row")?.offsetHeight || ROW_PX;
      // Leave room for the column header and the pager.
      setRows(Math.max(MIN_ROWS, Math.floor((entry.contentRect.height - 80) / row)));
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return [ref, rows] as const;
}

/** The turn of its task's conversation each session was, by start time (ADR-021). */
export function turnsByTask(sessions: SessionListItem[]): Map<string, number> {
  const turns = new Map<string, number>();
  const byTask = new Map<string, SessionListItem[]>();
  for (const s of sessions) {
    if (!s.taskId) continue;
    byTask.set(s.taskId, [...(byTask.get(s.taskId) ?? []), s]);
  }
  for (const list of byTask.values()) {
    [...list]
      .sort((a, b) => a.createdAt.localeCompare(b.createdAt))
      .forEach((s, i) => turns.set(s.id, i + 1));
  }
  return turns;
}

function SessionList({ tab }: { tab: SessionListTab }) {
  const navigate = useApp((s) => s.navigate);
  // Up to 1,000 sessions, paged here: plenty for one person's local history.
  const sessions = useSessions({}, 1_000);
  const projects = useProjects();
  const [projectId, setProjectId] = useState("");
  const [page, setPage] = useState(0);
  const [listRef, pageSize] = useRowsThatFit<HTMLDivElement>();
  const inProject = (sessions.data ?? []).filter((s) => !projectId || s.projectId === projectId);
  const all = inProject;
  const shown = filterSessions(all, tab);
  const turns = turnsByTask(sessions.data ?? []);
  const lastPage = Math.max(0, Math.ceil(shown.length / pageSize) - 1);
  const current = Math.min(page, lastPage);
  const pageRows = shown.slice(current * pageSize, (current + 1) * pageSize);
  return (
    <>
      <PageHeader>
        <Title>Agent sessions</Title>
        <span className="small text-ink-muted">
          Managed sessions run detached and keep going when AAOP quits.
        </span>
        <Spacer />
      </PageHeader>
      <div className="flex flex-wrap items-center gap-3 border-b border-line px-6 py-2">
        <Segmented
          label="Session filter"
          value={tab}
          onChange={(value) => {
            setPage(0);
            navigate({ name: "sessions", tab: value });
          }}
          options={[
            { value: "active", label: `Active · ${filterSessions(all, "active").length}` },
            {
              value: "attention",
              label: `Failed or unknown · ${filterSessions(all, "attention").length}`,
            },
            { value: "all", label: `All · ${all.length}` },
          ]}
        />
        <select
          aria-label="Project"
          className="ao-field"
          style={{ width: "auto", minWidth: 180, maxWidth: 280 }}
          value={projectId}
          onChange={(e) => {
            setProjectId(e.target.value);
            setPage(0);
          }}
        >
          <option value="">All projects</option>
          {(projects.data ?? []).map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
        <div className="flex-1" />
        <Pager page={current} pageSize={pageSize} total={shown.length} onPage={setPage} />
      </div>
      <div ref={listRef} className="min-h-0 flex-1 overflow-auto">
        <QueryState query={sessions} what="sessions" />
        {sessions.data && all.length === 0 ? (
          <div className="p-6">
            <EmptyState
              title="No sessions yet"
              body="Sessions start when you launch a task. Each one is Claude Code running headless in the task's worktree."
              action={
                <button
                  type="button"
                  className="ao-btn ao-btn-primary"
                  onClick={() => navigate({ name: "task-new" })}
                >
                  Create task
                </button>
              }
            />
          </div>
        ) : sessions.data && shown.length === 0 ? (
          <p className="small p-6 text-ink-faint">No sessions in this list.</p>
        ) : (
          <div role="grid" aria-label="Sessions">
            <div
              className="label grid gap-3 border-b border-line px-4 py-1 text-ink-faint"
              style={{ gridTemplateColumns: SESSION_COLUMNS }}
              role="row"
            >
              <span />
              <span role="columnheader">Session · task</span>
              <span role="columnheader">Provider · origin</span>
              <span role="columnheader">Model</span>
              <span role="columnheader" className="text-right">
                Duration
              </span>
              <span role="columnheader" className="text-right">
                Active
              </span>
            </div>
            {pageRows.map((s) => (
              <SessionRow
                key={s.id}
                session={s}
                turn={turns.get(s.id)}
                onOpen={() => navigate({ name: "sessions", sessionId: s.id, tab })}
              />
            ))}
          </div>
        )}
      </div>
    </>
  );
}
