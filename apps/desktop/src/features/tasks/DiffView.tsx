import { useMemo } from "react";
import type { Diff } from "../../lib/api";
import { cn } from "../../lib/cn";
import { EmptyState } from "../../components/aaop/EmptyState";

const MAX_LINES = 4000;

/** Files changed against the base, untracked included, and the patch (TDS §5.9). */
export function DiffView({ diff }: { diff: Diff }) {
  const all = useMemo(() => diff.patch.split("\n"), [diff.patch]);
  // Rendering is capped so a huge patch cannot freeze the window.
  const lines = all.slice(0, MAX_LINES);
  if (diff.files.length === 0) {
    return (
      <EmptyState
        title="No changes"
        body={`The worktree matches its base ${diff.baseRef.slice(0, 7)}.`}
      />
    );
  }
  return (
    <div className="flex flex-col gap-4">
      <section className="ao-card" style={{ gap: "var(--space-2)" }}>
        <div className="flex items-center gap-2">
          <h3 className="heading m-0">Changes</h3>
          <span className="small text-ink-faint">
            vs base {diff.baseRef.slice(0, 7)} · not committed by AAOP
          </span>
        </div>
        <div
          className="mono grid gap-x-3 gap-y-[2px]"
          style={{ gridTemplateColumns: "minmax(0,1fr) auto" }}
        >
          {diff.files.map((f) => (
            <div key={f.path} className="contents">
              <span className="truncate">
                {f.path}
                {f.status !== "modified" ? (
                  <span className="text-ink-faint">
                    {" "}
                    {f.status === "untracked" ? "new" : f.status}
                  </span>
                ) : null}
              </span>
              <span className="text-ink-muted">
                {f.additions === null ? "binary" : `+${f.additions} −${f.deletions ?? 0}`}
              </span>
            </div>
          ))}
        </div>
        {diff.truncated || all.length > MAX_LINES ? (
          <p className="small m-0 text-ink-faint">The patch below is cut short; it is large.</p>
        ) : null}
      </section>
      <pre className="ao-code overflow-auto" style={{ padding: 0 }} aria-label="Patch">
        {lines.map((line, i) => (
          <div
            key={i}
            className={cn(
              "px-3",
              line.startsWith("+") && !line.startsWith("+++") && "ao-diff-add",
              line.startsWith("-") && !line.startsWith("---") && "ao-diff-del",
              (line.startsWith("diff --git") || line.startsWith("@@")) && "text-ink-faint",
            )}
          >
            {line || " "}
          </div>
        ))}
      </pre>
    </div>
  );
}
