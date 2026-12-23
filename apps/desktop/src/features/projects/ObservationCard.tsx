import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { QueryState } from "../../components/aaop/EmptyState";
import { StatusBadge } from "../../components/aaop/Status";
import {
  applyObservation,
  describeError,
  previewObservation,
  type IntegrationAction,
  type IntegrationPreview,
  type IntegrationState,
  type Project,
} from "../../lib/api";
import { cn } from "../../lib/cn";
import { homePath } from "../../lib/format";
import { lineDiff } from "../../lib/linediff";
import { useObservationStatus } from "../../lib/queries";

const STATE: Record<IntegrationState, { status: string; label: string }> = {
  not_installed: { status: "idle", label: "Not installed" },
  installed: { status: "passed", label: "Installed" },
  needs_repair: { status: "stalled", label: "Needs repair" },
  unsupported: { status: "unknown", label: "Unsupported" },
  settings_invalid: { status: "failed", label: "Settings file invalid" },
};

/** Opt-in observer hooks for Claude Code sessions started outside AAOP (TDS §7.5). */
export function ObservationCard({ project }: { project: Project }) {
  const status = useObservationStatus(project.id);
  const [action, setAction] = useState<IntegrationAction | null>(null);
  const s = status.data;
  return (
    <section aria-label="Observe Claude Code" className="ao-card">
      <div className="flex items-center gap-2">
        <h2 className="heading m-0">Observe Claude Code sessions</h2>
        {s ? <StatusBadge status={STATE[s.state].status} label={STATE[s.state].label} /> : null}
      </div>
      <p className="small m-0 text-ink-muted">
        Shows <span className="mono-small">claude</span> sessions you start yourself in this folder,
        through hooks in <span className="mono-small">.claude/settings.local.json</span>. AAOP only
        observes them: it cannot stop, resume or control those sessions. If AAOP is closed, the
        hooks do nothing and Claude Code is not slowed down.
      </p>
      <QueryState query={status} what="the integration" />
      {s?.problem ? (
        <p
          className={cn(
            "small m-0",
            s.state === "settings_invalid" ? "text-failed" : "text-ink-muted",
          )}
        >
          {s.problem}
        </p>
      ) : null}
      {s ? (
        <div className="flex flex-wrap gap-2">
          {s.state === "not_installed" ? (
            <Button size="sm" variant="primary" onClick={() => setAction("install")}>
              Install…
            </Button>
          ) : null}
          {s.state === "needs_repair" ? (
            <Button size="sm" variant="primary" onClick={() => setAction("install")}>
              Repair…
            </Button>
          ) : null}
          {s.state === "installed" || s.state === "needs_repair" ? (
            <Button size="sm" onClick={() => setAction("uninstall")}>
              Uninstall…
            </Button>
          ) : null}
        </div>
      ) : null}
      {action ? (
        <ChangeDialog
          projectId={project.id}
          action={action}
          repair={s?.state === "needs_repair"}
          onClose={() => setAction(null)}
        />
      ) : null}
    </section>
  );
}

function ChangeDialog({
  projectId,
  action,
  repair,
  onClose,
}: {
  projectId: string;
  action: IntegrationAction;
  repair: boolean;
  onClose: () => void;
}) {
  const client = useQueryClient();
  const [preview, setPreview] = useState<IntegrationPreview | null>(null);
  const load = useMutation({
    mutationFn: () => previewObservation(projectId, action),
    onSuccess: setPreview,
  });
  const apply = useMutation({
    meta: { success: "Changes applied" },
    mutationFn: (p: IntegrationPreview) => applyObservation(projectId, action, p.beforeHash),
    onSuccess: onClose,
    onSettled: () => void client.invalidateQueries(),
  });
  if (!preview && load.isIdle) load.mutate();
  const verb = action === "uninstall" ? "Uninstall" : repair ? "Repair" : "Install";
  return (
    <Dialog.Root open onOpenChange={(o) => (o ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog" style={{ width: "min(760px, 92vw)" }}>
          <Dialog.Title className="heading m-0">{verb} observer hooks</Dialog.Title>
          <Dialog.Description className="small m-0 text-ink-muted">
            {action === "uninstall"
              ? "Removes only the hooks AAOP added. Everything else in the file stays as it is."
              : "Adds AAOP's hooks after your own. Each hook runs the AAOP app in observer mode, in the background; it never allows or denies anything."}
          </Dialog.Description>
          {load.isError ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(load.error)}
            </p>
          ) : null}
          {preview ? (
            <PreviewDiff preview={preview} />
          ) : load.isPending ? (
            <p className="small m-0">Reading the settings file…</p>
          ) : null}
          {apply.isError ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(apply.error)}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button
              variant={action === "uninstall" ? "danger" : "primary"}
              disabled={!preview || !preview.changes || apply.isPending}
              onClick={() => preview && apply.mutate(preview)}
            >
              {preview && !preview.changes ? "Nothing to change" : `${verb} hooks`}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function PreviewDiff({ preview }: { preview: IntegrationPreview }) {
  const lines = lineDiff(preview.before, preview.after);
  const fileNote =
    preview.before === null
      ? "new file"
      : preview.after === null
        ? "file will be removed"
        : "changed";
  return (
    <div className="flex flex-col gap-2">
      <div className="small flex gap-2">
        <span className="mono-small">{homePath(preview.settingsPath)}</span>
        <span className="text-ink-faint">{fileNote}</span>
      </div>
      <pre
        className="ao-code m-0 overflow-auto"
        style={{ padding: 0, maxHeight: 360 }}
        aria-label="Settings change"
      >
        {lines.map((l, i) => (
          <div
            key={i}
            className={cn(
              "px-3",
              l.kind === "add" && "ao-diff-add",
              l.kind === "del" && "ao-diff-del",
            )}
          >
            {l.kind === "add" ? "+ " : l.kind === "del" ? "- " : "  "}
            {l.text}
          </div>
        ))}
      </pre>
      {preview.excludeLine && preview.excludePath ? (
        <div className="flex flex-col gap-1">
          <span className="small">
            <span className="mono-small">{homePath(preview.excludePath)}</span>{" "}
            <span className="text-ink-faint">
              local to this clone, never committed; keeps the settings file out of Git
            </span>
          </span>
          <pre className="ao-code m-0" style={{ padding: 0 }} aria-label="Git exclude change">
            <div className="ao-diff-add px-3">+ {preview.excludeLine}</div>
          </pre>
        </div>
      ) : null}
    </div>
  );
}
