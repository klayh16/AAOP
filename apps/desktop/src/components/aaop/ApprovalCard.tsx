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
/** A Bash request that asks to run outside Claude Code's sandbox (ADR-027). */
export function leavesSandbox(approval: Pick<ApprovalListItem, "operationPayload">): boolean {
  const input = (approval.operationPayload as { input?: { dangerouslyDisableSandbox?: unknown } })
    ?.input;
  return input?.dangerouslyDisableSandbox === true;
}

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

const COLLAPSE_LINES = 8;
const COLLAPSE_CHARS = 600;
const PREVIEW_LINES = 6;

/** Long input starts folded to its first lines; the whole of it is one click away. */
export function CommandInput({ text }: { text: string }) {
  const lines = text.split("\n");
  const long = lines.length > COLLAPSE_LINES || text.length > COLLAPSE_CHARS;
  const [open, setOpen] = useState(false);
  if (!long) return <pre className="ao-code">{text}</pre>;
  const head = lines.slice(0, PREVIEW_LINES).join("\n");
  const preview = head.length > COLLAPSE_CHARS ? `${head.slice(0, COLLAPSE_CHARS)}…` : head;
  return (
    <div className="flex flex-col gap-1">
      <pre className={cn("ao-code", !open && "ao-code-folded")}>{open ? text : preview}</pre>
      <div>
        <Button size="sm" variant="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open
            ? "Show less"
            : lines.length > PREVIEW_LINES
              ? `Show all ${lines.length} lines`
              : `Show all ${text.length} characters`}
        </Button>
      </div>
    </div>
  );
}

const RISK_DOT: Record<string, string> = {
  critical: "var(--status-failed)",
  high: "var(--status-failed)",
  medium: "var(--status-attention)",
  low: "var(--ink-faint)",
};

/** What the call does and where the risk is (AAOP's reading of the input; the input stays below). */
export function ApprovalSummary({ approval }: { approval: Pick<ApprovalListItem, "analysis"> }) {
  const analysis = approval.analysis;
  if (!analysis) return null;
  return (
    <div className="ao-approval-summary" aria-label="Summary">
      {analysis.description ? (
        <p className="body m-0">
          <span className="text-ink-muted">The agent says: </span>
          {analysis.description}
        </p>
      ) : null}
      {analysis.actions.length ? (
        <div className="flex flex-col gap-0.5">
          <span className="label text-ink-muted">What it does</span>
          <ul className="small m-0 flex list-disc flex-col gap-0.5 pl-[18px]">
            {analysis.actions.map((a) => (
              <li key={a} className="break-words">
                {a}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      <div className="flex flex-col gap-0.5">
        <span className="label text-ink-muted">Risks</span>
        {analysis.risks.length ? (
          <ul className="small m-0 flex flex-col gap-0.5 p-0" style={{ listStyle: "none" }}>
            {analysis.risks.map((r) => (
              <li key={r.text} className="flex items-baseline gap-2" data-level={r.level}>
                <span
                  aria-hidden="true"
                  className="inline-block h-2 w-2 flex-none rounded-full"
                  style={{ background: RISK_DOT[r.level] }}
                />
                <span className="break-words">
                  <span className="sr-only">{r.level} risk: </span>
                  {r.text}
                </span>
              </li>
            ))}
          </ul>
        ) : (
          <span className="small text-ink-faint">
            {!analysis.actions.length
              ? "Reads only; nothing found that changes files."
              : analysis.actions.every((x) => x.startsWith("Cleans up"))
                ? "Nothing risky found: it only cleans up temporary files."
                : "Nothing risky found: changes stay inside the project or temporary folders."}
          </span>
        )}
      </div>
    </div>
  );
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
          approval.decisionSource === "auto"
            ? "Allowed automatically"
            : approval.decisionSource === "policy"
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
  onAddRule,
  onOpenTask,
}: {
  approval: ApprovalListItem;
  selected?: boolean;
  busy?: boolean;
  onAllow?: () => void;
  onAllowSession?: () => void;
  onDeny?: () => void;
  /** Opens the dialog that adds rules for this request. */
  onAddRule?: (() => void) | undefined;
  onOpenTask?: (() => void) | undefined;
}) {
  const pending = approval.status === "pending";
  const now = useNow(pending);
  const info = outcome(approval);
  const level = approval.analysis?.level ?? approval.riskLevel;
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
        {level === "high" || level === "critical" ? (
          <span className="ao-chip ao-chip-danger">{level} risk</span>
        ) : null}
        {leavesSandbox(approval) ? (
          <span className="ao-chip ao-chip-warn">Asks to run outside the sandbox</span>
        ) : null}
        <span className="flex-1" />
        {pending ? (
          <span className="ao-timer" title="Denied automatically when the timer ends">
            {remaining(approval.timeoutAt, now)} left
          </span>
        ) : null}
      </div>
      <ApprovalSummary approval={approval} />
      <CommandInput text={approvalInput(approval)} />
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
          {onAddRule ? (
            <Button variant="ghost" disabled={busy} onClick={onAddRule}>
              Add rule…
            </Button>
          ) : null}
          <span className="ao-spacer" />
          <Button variant="danger" kbd="D" disabled={busy} onClick={onDeny}>
            Deny
          </Button>
        </div>
      ) : info.note ? (
        <div className="ao-note">{info.note}</div>
      ) : null}
    </article>
  );
}
