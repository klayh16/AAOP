import { useInfiniteQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Button, Segmented } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { PageHeader, Spacer, Title } from "../../components/aaop/Layout";
import { TimelineBox } from "../../components/aaop/Timeline";
import { listEvents, type AgentEvent, type EventFilter } from "../../lib/api";
import { useProjects, useSessions, useTasks } from "../../lib/queries";

const PAGE = 200;

type Kind = "all" | "tools" | "messages" | "sessions" | "warnings";

const KIND_TYPES: Record<Exclude<Kind, "all">, string[]> = {
  tools: ["tool.started", "tool.completed", "tool.failed"],
  messages: ["assistant.message"],
  sessions: [
    "session.started",
    "session.completed",
    "session.failed",
    "session.interrupted",
    "recovery.reconciled",
  ],
  warnings: ["provider.warning", "unknown.provider_event", "environment.failure"],
};

/** Chronological event stream with filters; raw payloads behind a disclosure (TDS §13.6). */
export function ActivityPage() {
  const projects = useProjects();
  const tasks = useTasks();
  const sessions = useSessions();
  const [projectId, setProjectId] = useState("");
  const [taskId, setTaskId] = useState("");
  const [sessionId, setSessionId] = useState("");
  const [source, setSource] = useState("");
  const [kind, setKind] = useState<Kind>("all");

  const filter: EventFilter = {
    projectId: projectId || null,
    taskId: taskId || null,
    sessionId: sessionId || null,
    eventTypes: kind === "all" ? [] : KIND_TYPES[kind],
    sources: source ? [source as AgentEvent["source"]] : [],
  };
  const feed = useInfiniteQuery({
    queryKey: ["events", filter],
    queryFn: ({ pageParam }) => listEvents(filter, pageParam, PAGE),
    initialPageParam: null as { receivedAt: string; id: string } | null,
    getNextPageParam: (last) => {
      const oldest = last[last.length - 1];
      return last.length === PAGE && oldest
        ? { receivedAt: oldest.receivedAt, id: oldest.id }
        : undefined;
    },
  });
  const events = feed.data?.pages.flat() ?? [];

  return (
    <>
      <PageHeader>
        <Title>Activity</Title>
        <span className="small text-ink-muted">Every event from every session, newest first.</span>
        <Spacer />
      </PageHeader>
      <div className="flex flex-wrap items-center gap-2 border-b border-line px-6 py-2">
        <Segmented
          label="Event kind"
          value={kind}
          onChange={setKind}
          options={[
            { value: "all", label: "All" },
            { value: "tools", label: "Tools" },
            { value: "messages", label: "Messages" },
            { value: "sessions", label: "Session lifecycle" },
            { value: "warnings", label: "Warnings" },
          ]}
        />
        <div className="flex-1" />
        <Select
          label="Project"
          value={projectId}
          onChange={setProjectId}
          options={(projects.data ?? []).map((p) => [p.id, p.name])}
        />
        <Select
          label="Task"
          value={taskId}
          onChange={setTaskId}
          options={(tasks.data ?? []).map((t) => [t.id, t.title])}
        />
        <Select
          label="Session"
          value={sessionId}
          onChange={setSessionId}
          options={(sessions.data ?? []).map((s) => [s.id, s.title ?? s.id.slice(-6)])}
        />
        <Select
          label="Source"
          value={source}
          onChange={setSource}
          options={["stdout", "stderr", "app", "recovery"].map((s) => [s, s])}
        />
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        <div className="flex max-w-[960px] flex-col gap-3 p-6">
          <QueryState query={feed} what="activity" />
          {feed.data && events.length === 0 ? (
            <EmptyState
              title="No events"
              body="Events appear here as sessions run. Try clearing the filters."
            />
          ) : null}
          {events.length > 0 ? <TimelineBox events={events} showRaw newestFirst /> : null}
          {feed.hasNextPage ? (
            <div>
              <Button
                size="sm"
                disabled={feed.isFetchingNextPage}
                onClick={() => void feed.fetchNextPage()}
              >
                {feed.isFetchingNextPage ? "Loading…" : "Load older events"}
              </Button>
            </div>
          ) : null}
        </div>
      </div>
    </>
  );
}

function Select({
  label,
  value,
  onChange,
  options,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  options: [string, string][];
}) {
  return (
    <select
      className="ao-field"
      style={{ width: 160, height: 28, padding: "0 8px" }}
      aria-label={label}
      value={value}
      onChange={(e) => onChange(e.target.value)}
    >
      <option value="">All {label.toLowerCase()}s</option>
      {options.map(([id, name]) => (
        <option key={id} value={id}>
          {name}
        </option>
      ))}
    </select>
  );
}
