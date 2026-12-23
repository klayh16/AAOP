import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useApp } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { StatusBadge } from "../../components/aaop/Status";
import {
  cancelVerification,
  describeError,
  getVerificationLog,
  runVerification,
  type RunView,
  type TaskListItem,
  type VerificationCommand,
  type VerificationView,
} from "../../lib/api";
import { ago } from "../../lib/format";
import { useVerification } from "../../lib/queries";
import { includes } from "../../lib/status";

/** Task states from which the user can (re-)run the checks (TDS §6.1). */
export const RERUNNABLE = ["completed_unverified", "failed", "blocked"] as const;

export function canRunVerification(
  task: TaskListItem,
  view: VerificationView | undefined,
): boolean {
  return Boolean(
    view && view.presets.length > 0 && !view.running && includes(RERUNNABLE, task.status),
  );
}

function shortFp(fp: string | null | undefined): string {
  return fp ? fp.slice(0, 7) : "—";
}

function took(run: RunView): string {
  if (!run.startedAt || !run.endedAt) return "";
  const ms = Date.parse(run.endedAt) - Date.parse(run.startedAt);
  return Number.isNaN(ms) ? "" : `${(ms / 1000).toFixed(1)}s`;
}

export function useRunVerification(taskId: string) {
  const client = useQueryClient();
  return useMutation({
    meta: { success: "Checks started" },
    mutationFn: () => runVerification(taskId),
    onSettled: () => void client.invalidateQueries(),
  });
}

/** Checks bound to the exact files they ran on; a changed artifact makes them stale (TDS §11.4). */
export function VerificationPanel({ task }: { task: TaskListItem }) {
  const navigate = useApp((s) => s.navigate);
  const view = useVerification(task.id, true);
  const run = useRunVerification(task.id);
  const cancel = useMutation({ mutationFn: () => cancelVerification(task.id) });
  if (!view.data) return <QueryState query={view} what="verification" />;
  const v = view.data;
  if (v.presets.length === 0) {
    return (
      <EmptyState
        title="No verification presets"
        body="Add the checks that prove a task done (tests, type check, lint) to the project. Until then tasks end as completed but unverified."
        action={
          task.projectId ? (
            <Button onClick={() => navigate({ name: "projects", projectId: task.projectId ?? "" })}>
              Open project settings
            </Button>
          ) : undefined
        }
      />
    );
  }
  const latestByPreset = new Map(v.latest.map((r) => [r.commandId ?? r.commandName, r]));
  return (
    <div className="flex max-w-[860px] flex-col gap-4">
      <section className="ao-card" style={{ padding: 0, gap: 0 }} aria-label="Verification">
        <div
          className="ao-card-head"
          style={{
            padding: "var(--space-3) var(--space-4)",
            borderBottom: "1px solid var(--line)",
          }}
        >
          <span className="ao-card-title">Verification</span>
          {v.running ? <StatusBadge status="running" label="Running" plain /> : null}
          <span className="flex-1" />
          <span
            className="mono-small whitespace-nowrap text-ink-faint"
            title={v.currentFingerprint ?? v.fingerprintProblem ?? ""}
          >
            current fp {shortFp(v.currentFingerprint)}
          </span>
          {v.running ? (
            <Button
              size="sm"
              variant="danger"
              disabled={cancel.isPending}
              onClick={() => cancel.mutate()}
            >
              Cancel
            </Button>
          ) : (
            <Button
              size="sm"
              kbd="R"
              disabled={!canRunVerification(task, v) || run.isPending}
              title={
                canRunVerification(task, v)
                  ? undefined
                  : `Available when the task is ${RERUNNABLE.join(", ").replace(/_/g, " ")}`
              }
              onClick={() => run.mutate()}
            >
              Run all
            </Button>
          )}
        </div>
        {v.presets.map((preset) => (
          <PresetRow key={preset.id} preset={preset} run={latestByPreset.get(preset.id)} />
        ))}
      </section>
      {run.isError ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(run.error)}
        </p>
      ) : null}
      {v.fingerprintProblem ? (
        <p className="small m-0 text-ink-faint">Fingerprint unavailable: {v.fingerprintProblem}</p>
      ) : null}
      {v.history.length > v.latest.length ? (
        <details className="ao-raw">
          <summary>Earlier runs ({v.history.length - v.latest.length})</summary>
          <ul className="small mt-2 flex list-none flex-col gap-1 p-0 text-ink-muted">
            {v.history
              .filter((h) => !v.latest.some((l) => l.id === h.id))
              .map((h) => (
                <li key={h.id} className="flex items-center gap-2">
                  <StatusBadge status={h.status} iconOnly plain />
                  {h.commandName} · {h.summary ?? h.status} · fp {shortFp(h.artifactFingerprint)} ·{" "}
                  {ago(h.endedAt ?? h.startedAt)} ago
                </li>
              ))}
          </ul>
        </details>
      ) : null}
    </div>
  );
}

function PresetRow({ preset, run }: { preset: VerificationCommand; run: RunView | undefined }) {
  const [open, setOpen] = useState(false);
  const argv = [preset.executable, ...preset.args].join(" ");
  const stale = Boolean(run?.stale);
  const status = !run ? "draft" : stale ? "unknown" : run.status;
  const note = !run
    ? "Not run yet."
    : stale
      ? `Stale: ran on fp ${shortFp(run.artifactFingerprint)}, files changed since.`
      : run.status === "mutated_artifact"
        ? "Changed files while running, so the result is not evidence. Remove --fix or run the formatter as a setup step."
        : (run.summary ?? "");
  return (
    <div className="ao-verif">
      <StatusBadge status={status} iconOnly plain />
      <div className="min-w-0">
        <div className={stale ? "ao-stale" : undefined} style={{ fontWeight: 500 }}>
          {preset.name}
          <span className="ao-mono ao-faint" style={{ marginLeft: 8, fontWeight: 400 }}>
            {argv}
          </span>
          {!preset.required ? <span className="ao-chip ml-2">optional</span> : null}
        </div>
        <div className="ao-note">{note}</div>
        {run && run.status !== "queued" ? (
          <button type="button" className="ao-link mt-1" onClick={() => setOpen(!open)}>
            {open ? "Hide output" : "Show output"}
          </button>
        ) : null}
        {open && run ? <RunLog runId={run.id} /> : null}
      </div>
      <div className="ao-row-flex">
        {run ? (
          stale ? (
            <StatusBadge status="unknown" label="Stale" />
          ) : (
            <StatusBadge status={run.status} />
          )
        ) : null}
        <span className="small text-ink-faint">{run ? took(run) : ""}</span>
      </div>
    </div>
  );
}

function RunLog({ runId }: { runId: string }) {
  const [stream, setStream] = useState<"stdout" | "stderr">("stdout");
  const log = useQuery({
    queryKey: ["verification-log", runId, stream],
    queryFn: () => getVerificationLog(runId, stream),
  });
  return (
    <div className="mt-2">
      <div className="flex gap-1">
        {(["stdout", "stderr"] as const).map((s) => (
          <button
            key={s}
            type="button"
            className="ao-tab"
            aria-selected={stream === s}
            onClick={() => setStream(s)}
          >
            {s}
          </button>
        ))}
      </div>
      <pre className="ao-code mt-1 max-h-[240px] overflow-auto">
        {log.data ? log.data || "(empty)" : "Loading…"}
      </pre>
    </div>
  );
}
