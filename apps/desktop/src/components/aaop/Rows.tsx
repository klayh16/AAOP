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

export const TASK_COLUMNS = "20px minmax(0,1fr) 120px 150px 72px";

export function TaskListHeader() {
  return (
    <div
      className="label grid gap-3 border-b border-line px-4 py-1 text-ink-faint"
      style={{ gridTemplateColumns: TASK_COLUMNS }}
      role="row"
    >
      <span />
      <span role="columnheader">Task</span>
      <span role="columnheader">Project</span>
      <span role="columnheader">Status</span>
      <span role="columnheader" className="text-right">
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
      className="ao-row ao-task-row"
      style={{ gridTemplateColumns: TASK_COLUMNS }}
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
      <div className="ao-cell">{task.projectName ?? "No project"}</div>
      <div className="min-w-0 overflow-hidden">
        <StatusBadge status={task.status} reason={task.statusReason} plain />
      </div>
      <div className="ao-cell-right">{ago(task.updatedAt)}</div>
    </div>
  );
}

export const SESSION_COLUMNS = "20px minmax(0,1fr) 150px 120px 56px 48px";

export function SessionRow({
  session,
  selected = false,
  onOpen,
}: {
  session: SessionListItem;
  selected?: boolean;
  onOpen: () => void;
}) {
  const ended = session.endedAt;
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
          {session.taskTitle ?? "unassigned"}
        </span>
      </div>
      <div className="ao-row-flex">
        <span className="ao-chip">Claude Code</span>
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
