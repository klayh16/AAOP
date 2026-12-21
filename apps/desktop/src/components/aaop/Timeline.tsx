import type { AgentEvent } from "../../lib/api";
import { clock } from "../../lib/format";
import { StatusBadge } from "./Status";

/** Status glyph for a normalized event type. */
export function eventStatus(event: Pick<AgentEvent, "eventType" | "source">): string {
  switch (event.eventType) {
    case "session.started":
    case "session.resumed":
      // Events are points in time; a spinning glyph would read as still running.
      return "started";
    case "session.completed":
      return "completed";
    case "session.failed":
    case "tool.failed":
    case "environment.failure":
      return "failed";
    case "tool.completed":
      return "passed";
    case "tool.started":
      return "running";
    case "session.interrupted":
      return "interrupted";
    case "session.waiting_for_approval":
      return "waiting_for_approval";
    case "provider.warning":
      return "stalled";
    case "recovery.reconciled":
    case "unknown.provider_event":
      return "unknown";
    default:
      return "idle";
  }
}

export function TimelineItem({ event, showRaw = false }: { event: AgentEvent; showRaw?: boolean }) {
  return (
    <div className="ao-tl">
      <div className="ao-tl-time" title={event.occurredAt ?? event.receivedAt}>
        {clock(event.occurredAt ?? event.receivedAt)}
      </div>
      <div className="ao-tl-dot">
        <StatusBadge status={eventStatus(event)} iconOnly plain />
      </div>
      <div className="ao-tl-body">
        <div className="break-words">{event.summary}</div>
        <div className="ao-tl-meta">
          <span className="ao-tl-src">{event.eventType}</span>
          <span className="ao-chip">{event.source}</span>
        </div>
        {showRaw ? (
          <details className="ao-raw mt-1">
            <summary>Details</summary>
            <pre className="ao-tl-detail">{JSON.stringify(event.payload, null, 2)}</pre>
          </details>
        ) : null}
      </div>
    </div>
  );
}

export function TimelineBox({
  events,
  showRaw = false,
}: {
  events: AgentEvent[];
  showRaw?: boolean;
}) {
  return (
    <div className="rounded-lg border border-line bg-bg-100 px-4 py-2">
      {events.map((e) => (
        <TimelineItem key={e.id} event={e} showRaw={showRaw} />
      ))}
    </div>
  );
}
