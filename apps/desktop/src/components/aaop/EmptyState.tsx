import type { ReactNode } from "react";
import { cn } from "../../lib/cn";
import { describeError } from "../../lib/api";
import { StatusBadge } from "./Status";

type Kind = "empty" | "error" | "loading" | "stale";

/** Empty, error, loading and stale states (TDS §13.8–13.9). */
export function EmptyState({
  kind = "empty",
  title,
  body,
  action,
}: {
  kind?: Kind;
  title: string;
  body?: ReactNode;
  action?: ReactNode;
}) {
  if (kind === "loading") {
    return (
      <div className="ao-stage" role="status" aria-label={title}>
        {[72, 56, 64].map((w) => (
          <div key={w} className="ao-skel" style={{ width: `${w}%` }} />
        ))}
      </div>
    );
  }
  if (kind === "stale") {
    return (
      <div className="ao-banner" role="status">
        <StatusBadge status="unknown" iconOnly plain />
        {title}
        {action ? <span className="ml-auto">{action}</span> : null}
      </div>
    );
  }
  return (
    <div
      className={cn("ao-empty", kind === "error" && "ao-empty-error")}
      role={kind === "error" ? "alert" : undefined}
    >
      {kind === "error" ? <StatusBadge status="failed" iconOnly plain /> : null}
      <div className="ao-empty-title">{title}</div>
      {body ? <div className="ao-empty-body">{body}</div> : null}
      {action ?? null}
    </div>
  );
}

/** Standard rendering for a query's loading / error state; `null` once data is there. */
export function QueryState({
  query,
  what,
}: {
  query: { isPending: boolean; isError: boolean; error: unknown; refetch: () => unknown };
  what: string;
}) {
  if (query.isPending) return <EmptyState kind="loading" title={`Loading ${what}`} />;
  if (query.isError) {
    return (
      <EmptyState
        kind="error"
        title={`Could not load ${what}`}
        body={describeError(query.error)}
        action={
          <button type="button" className="ao-btn ao-btn-sm" onClick={() => void query.refetch()}>
            Try again
          </button>
        }
      />
    );
  }
  return null;
}
