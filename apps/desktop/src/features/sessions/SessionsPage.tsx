import { useApp, type SessionListTab } from "../../app/store";
import { Segmented } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { PageHeader, Spacer, Title } from "../../components/aaop/Layout";
import { SESSION_COLUMNS, SessionRow } from "../../components/aaop/Rows";
import type { SessionListItem } from "../../lib/api";
import { useSessions } from "../../lib/queries";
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

function SessionList({ tab }: { tab: SessionListTab }) {
  const navigate = useApp((s) => s.navigate);
  const sessions = useSessions();
  const all = sessions.data ?? [];
  const shown = filterSessions(all, tab);
  return (
    <>
      <PageHeader>
        <Title>Agent sessions</Title>
        <span className="small text-ink-muted">
          Managed sessions run detached and keep going when AAOP quits.
        </span>
        <Spacer />
      </PageHeader>
      <div className="border-b border-line px-6 py-2">
        <Segmented
          label="Session filter"
          value={tab}
          onChange={(value) => navigate({ name: "sessions", tab: value })}
          options={[
            { value: "active", label: `Active · ${filterSessions(all, "active").length}` },
            {
              value: "attention",
              label: `Failed or unknown · ${filterSessions(all, "attention").length}`,
            },
            { value: "all", label: `All · ${all.length}` },
          ]}
        />
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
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
            {shown.map((s) => (
              <SessionRow
                key={s.id}
                session={s}
                onOpen={() => navigate({ name: "sessions", sessionId: s.id, tab })}
              />
            ))}
          </div>
        )}
      </div>
    </>
  );
}
