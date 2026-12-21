import { useEffect, useState } from "react";
import type { ApprovalListItem } from "../../lib/api";
import { cn } from "../../lib/cn";
import { homePath, shortId } from "../../lib/format";
import { Button } from "./Controls";
import { StatusBadge } from "./Status";

/** Re-renders every second while mounted (for countdowns). */
export function useNow(active = true): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [active]);
  return now;
}

/** `8:42` until the deadline; `0:00` once passed. */
export function remaining(timeoutAt: string | null, now: number): string {
  if (!timeoutAt) return "";
  const ms = Math.max(0, Date.parse(timeoutAt) - now);
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** The exact input the agent asked for, never truncated (TDS §7.5.1). */
export function approvalInput(approval: ApprovalListItem): string {
  const input = approval.operationPayload.input;
  if (
    input &&
    typeof input === "object" &&
    "command" in input &&
    typeof input.command === "string"
  ) {
    const rest = Object.fromEntries(Object.entries(input).filter(([k]) => k !== "command"));
    return Object.keys(rest).length > 0
      ? `${input.command}\n\n${JSON.stringify(rest, null, 2)}`
      : input.command;
  }
  return JSON.stringify(input ?? null, null, 2);
}

/** Outcome label for a decided request. */
export function outcome(approval: ApprovalListItem): {
  status: string;
  label: string;
  note: string;
} {
  switch (approval.status) {
    case "pending":
      return { status: "waiting_for_approval", label: "Needs approval", note: "" };
    case "approved":
      return {
        status: "passed",
        label:
          approval.decisionSource === "policy"
            ? "Allowed · session rule"
            : approval.scope === "session"
              ? "Allowed for this session"
              : "Allowed once",
        note: approval.decisionNote ?? "",
      };
    case "expired":
      return {
        status: "cancelled",
        label: "Denied · timed out",
        note: approval.decisionNote ?? "",
      };
    case "cancelled":
      return {
        status: "cancelled",
        label: "Closed · session ended",
        note: approval.decisionNote ?? "",
      };
    case "rejected":
      return approval.decisionSource === "app_unavailable"
        ? {
            status: "cancelled",
            label: "Denied · AAOP was closed",
            note: approval.decisionNote ?? "",
          }
        : {
            status: "cancelled",
            label: "Denied",
            note: approval.decisionNote ? `Message to the agent: ${approval.decisionNote}` : "",
          };
  }
}

export function ApprovalCard({
  approval,
  selected = false,
  busy = false,
  onAllow,
  onAllowSession,
  onDeny,
  onOpenTask,
}: {
  approval: ApprovalListItem;
  selected?: boolean;
  busy?: boolean;
  onAllow?: () => void;
  onAllowSession?: () => void;
  onDeny?: () => void;
  onOpenTask?: (() => void) | undefined;
}) {
  const pending = approval.status === "pending";
  const now = useNow(pending);
  const info = outcome(approval);
  return (
    <article
      className={cn("ao-card", pending ? "ao-approval" : "ao-approval-expired")}
      aria-label={`Permission request: ${approval.toolName ?? "tool"}`}
      aria-current={selected ? "true" : undefined}
      style={selected ? { outline: "2px solid var(--focus)", outlineOffset: 2 } : undefined}
    >
      <div className="ao-card-head">
        <StatusBadge status={info.status} label={info.label} />
        <span className="ao-card-title">{approval.toolName ?? "Tool"}</span>
        {approval.riskLevel === "high" || approval.riskLevel === "critical" ? (
          <span className="ao-chip">{approval.riskLevel} risk</span>
        ) : null}
        <span className="flex-1" />
        {pending ? (
          <span className="ao-timer" title="Denied automatically when the timer ends">
            {remaining(approval.timeoutAt, now)} left
          </span>
        ) : null}
      </div>
      <pre className="ao-code">{approvalInput(approval)}</pre>
      <dl className="ao-kv m-0">
        <dt>Task</dt>
        <dd>
          {approval.taskTitle ? (
            onOpenTask ? (
              <button type="button" className="ao-link" onClick={onOpenTask}>
                {approval.taskTitle}
              </button>
            ) : (
              approval.taskTitle
            )
          ) : (
            "Unassigned session"
          )}
        </dd>
        <dt>Folder</dt>
        <dd className="mono-small">{homePath(approval.workingDirectory)}</dd>
        <dt>Session</dt>
        <dd className="mono-small">
          {approval.sessionTitle ?? "session"} · {shortId(approval.sessionId)}
        </dd>
      </dl>
      {pending ? (
        <div className="ao-actions">
          <Button variant="approve" kbd="A" disabled={busy} onClick={onAllow}>
            Allow once
          </Button>
          <Button kbd="⇧A" disabled={busy} onClick={onAllowSession}>
            Allow {approval.toolName ?? "tool"} for session
          </Button>
          <span className="ao-spacer" />
          <Button variant="danger" kbd="D" disabled={busy} onClick={onDeny}>
            Deny…
          </Button>
        </div>
      ) : info.note ? (
        <div className="ao-note">{info.note}</div>
      ) : null}
    </article>
  );
}
