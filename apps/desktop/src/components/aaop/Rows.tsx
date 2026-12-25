import { providerName } from "../../lib/providers";
import type { KeyboardEvent } from "react";
import type { SessionListItem, TaskListItem } from "../../lib/api";
import { ago, duration, shortId } from "../../lib/format";
import { StatusBadge } from "./Status";

function activate(onOpen: () => void) {
  return {
    onClick: onOpen,
    onKeyDown: (e: KeyboardEvent) => {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        onOpen();
      }
    },
  };
}

/** Task rows use `.ao-task-grid`: it drops Project, then Updated, when the list is narrow. */
export function TaskListHeader() {
  return (
    <div
      className="label ao-task-grid grid gap-3 border-b border-line px-4 py-1 text-ink-faint"
      role="row"
    >
      <span />
      <span role="columnheader">Task</span>
      <span role="columnheader" className="ao-task-project">
        Project
      </span>
      <span role="columnheader">Status</span>
      <span role="columnheader" className="ao-task-updated text-right">
        Updated
      </span>
    </div>
  );
}

export function TaskRow({
  task,
  selected = false,
  onOpen,
}: {
  task: TaskListItem;
  selected?: boolean;
  onOpen: () => void;
}) {
  return (
    <div
      className="ao-row ao-task-row ao-task-grid"
      role="row"
      tabIndex={0}
      aria-selected={selected ? "true" : undefined}
      {...activate(onOpen)}
    >
      <StatusBadge status={task.status} reason={task.statusReason} iconOnly plain />
      <div className="ao-row-title">
        <span className="ao-row-id">{shortId(task.id)}</span>
        {task.title}
      </div>
      <div className="ao-cell ao-task-project">{task.projectName ?? "No project"}</div>
      <div className="min-w-0 overflow-hidden">
        <StatusBadge status={task.status} reason={task.statusReason} plain />
      </div>
      <div className="ao-cell-right ao-task-updated">{ago(task.updatedAt)}</div>
    </div>
  );
}

export const SESSION_COLUMNS = "20px minmax(0,1fr) 150px 120px 56px 48px";

/**
 * What a session row says after its title: the project, the task when its name differs from
 * the title, and the turn of the task's conversation. Never the title again.
 */
export function sessionSubtitle(session: SessionListItem, turn?: number): string {
  const parts = [session.projectName ?? "no project"];
  if (session.taskTitle && session.taskTitle !== session.title) parts.push(session.taskTitle);
  if (turn !== undefined) parts.push(`Turn ${turn}`);
  else if (!session.taskId) parts.push("no task");
  return parts.join(" · ");
}

/** For narrow places such as the task panel: status, title, origin, duration. */
export const COMPACT_SESSION_COLUMNS = "20px minmax(0,1fr) auto 56px";

export function SessionRow({
  session,
  selected = false,
  compact = false,
  turn,
  onOpen,
}: {
  session: SessionListItem;
  selected?: boolean;
  compact?: boolean;
  /** The turn of the task's conversation this session was (ADR-021). */
  turn?: number | undefined;
  onOpen: () => void;
}) {
  const ended = session.endedAt;
  if (compact) {
    return (
      <div
        className="ao-row"
        style={{ gridTemplateColumns: COMPACT_SESSION_COLUMNS }}
        role="row"
        tabIndex={0}
        aria-selected={selected ? "true" : undefined}
        title={`${providerName(session.provider)} · ${session.modelName ?? "model unknown"} · last activity ${ago(session.lastActivityAt ?? session.createdAt)} ago`}
        {...activate(onOpen)}
      >
        <StatusBadge status={session.status} reason={session.statusReason} iconOnly plain />
        <div className="ao-row-title">
          {turn !== undefined ? (
            <span className="ao-faint" style={{ fontWeight: 400 }}>{`Turn ${turn} · `}</span>
          ) : null}
          {session.title ?? "Untitled session"}
          {session.resumedFromSessionId ? (
            <span className="ao-faint" style={{ fontWeight: 400 }}>
              {" · resumed"}
            </span>
          ) : null}
        </div>
        <span className="ao-chip">{session.origin === "managed" ? "Managed" : "Observed"}</span>
        <div className="ao-cell-right" title="Duration">
          {duration(session.startedAt ?? session.createdAt, ended)}
        </div>
      </div>
    );
  }
  return (
    <div
      className="ao-row ao-session-row"
      style={{ gridTemplateColumns: SESSION_COLUMNS }}
      role="row"
      tabIndex={0}
      aria-selected={selected ? "true" : undefined}
      {...activate(onOpen)}
    >
      <StatusBadge status={session.status} reason={session.statusReason} iconOnly plain />
      <div className="ao-row-title">
        {session.title ?? "Untitled session"}
        <span className="ao-faint" style={{ fontWeight: 400 }}>
          {" · "}
          {sessionSubtitle(session, turn)}
        </span>
      </div>
      <div className="ao-row-flex">
        <span className="ao-chip">{providerName(session.provider)}</span>
        <span className="ao-chip">{session.origin === "managed" ? "Managed" : "Observed"}</span>
      </div>
      <div className="ao-cell">{session.modelName ?? "—"}</div>
      <div className="ao-cell-right" title="Duration">
        {duration(session.startedAt ?? session.createdAt, ended)}
      </div>
      <div className="ao-cell-right" title="Last activity">
        {ago(session.lastActivityAt ?? session.createdAt)}
      </div>
    </div>
  );
}
