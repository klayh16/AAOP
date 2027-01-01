import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useApp } from "../../app/store";
import { ConfirmDialog } from "../../components/aaop/ConfirmDialog";
import { Button } from "../../components/aaop/Controls";
import { SectionHead } from "../../components/aaop/Layout";
import { StatusBadge } from "../../components/aaop/Status";
import { toast } from "../../components/aaop/Toast";
import {
  describeError,
  getWorktreeReport,
  removeTaskWorktree,
  removeWorktrees,
  type TaskListItem,
  type WorktreeInfo,
} from "../../lib/api";
import { homePath } from "../../lib/format";

/** "812 MB", "1.4 GB"; "—" when unknown. */
export function bytes(n: number | null | undefined): string {
  if (n === null || n === undefined) return "—";
  if (n < 1024 * 1024) return `${Math.max(1, Math.round(n / 1024))} KB`;
  if (n < 1024 ** 3) return `${Math.round(n / 1024 ** 2)} MB`;
  return `${(n / 1024 ** 3).toFixed(1)} GB`;
}

function useReport(projectId: string) {
  return useQuery({
    queryKey: ["worktree-report", projectId],
    queryFn: () => getWorktreeReport(projectId),
  });
}

function RemoveOne({
  task,
  info,
  onClose,
}: {
  task: TaskListItem;
  info: WorktreeInfo | undefined;
  onClose: () => void;
}) {
  const client = useQueryClient();
  const changes = info?.changes ?? 0;
  const deletable = info?.branchDeletable ?? false;
  const [dropBranch, setDropBranch] = useState(deletable);
  const remove = useMutation({
    mutationFn: () => removeTaskWorktree(task.id, changes > 0, deletable && dropBranch),
    meta: { success: `Removed the worktree of ${task.title}` },
    onSuccess: onClose,
    onSettled: () => void client.invalidateQueries(),
  });
  return (
    <ConfirmDialog
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      title="Remove this worktree?"
      body={
        <div className="flex flex-col gap-2">
          <span>
            The folder of “{task.title}” ({bytes(info?.sizeBytes)}) is deleted.
          </span>
          {deletable ? (
            <label className="flex items-start gap-2">
              <input
                type="checkbox"
                className="mt-1"
                checked={dropBranch}
                onChange={(e) => setDropBranch(e.target.checked)}
              />
              <span>
                Also delete the branch <span className="mono-small">{task.branchName}</span>: it
                holds nothing that is not already in its base or the plan branch.
              </span>
            </label>
          ) : (
            <span>
              The branch <span className="mono-small">{task.branchName}</span> is kept
              {info?.uniqueCommits
                ? `: ${info.uniqueCommits} commit(s) are only on it.`
                : ", so committed work stays."}
            </span>
          )}
          {changes > 0 ? (
            <span className="text-failed">
              It has {changes} uncommitted change(s). They are lost if you remove it.
            </span>
          ) : null}
          {remove.error ? <span className="text-failed">{describeError(remove.error)}</span> : null}
        </div>
      }
      confirmLabel={changes > 0 ? `Remove and lose ${changes} change(s)` : "Remove worktree"}
      danger
      busy={remove.isPending}
      onConfirm={() => remove.mutate()}
    />
  );
}

function CleanUp({
  projectId,
  tasks,
  report,
  onClose,
}: {
  projectId: string;
  tasks: TaskListItem[];
  report: WorktreeInfo[];
  onClose: () => void;
}) {
  const client = useQueryClient();
  const [dropBranches, setDropBranches] = useState(true);
  const [chosen, setChosen] = useState<Set<string>>(
    new Set(report.filter((w) => w.safe).map((w) => w.taskId)),
  );
  const title = (id: string) => tasks.find((t) => t.id === id)?.title ?? id;
  const size = report
    .filter((w) => chosen.has(w.taskId))
    .reduce((n, w) => n + (w.sizeBytes ?? 0), 0);
  const remove = useMutation({
    mutationFn: () => removeWorktrees(projectId, [...chosen], dropBranches),
    onSuccess: (out) => {
      const freed = report
        .filter((w) => out.removed.includes(w.taskId))
        .reduce((n, w) => n + (w.sizeBytes ?? 0), 0);
      toast.success(
        `Removed ${out.removed.length} worktree(s), freed ${bytes(freed)}` +
          (out.branchesDeleted.length ? `, deleted ${out.branchesDeleted.length} branch(es)` : "") +
          (out.skipped.length ? `; ${out.skipped.length} skipped` : ""),
      );
      if (out.skipped.length === 0) onClose();
      setSkipped(out.skipped);
    },
    onSettled: () => void client.invalidateQueries(),
  });
  const [skipped, setSkipped] = useState<{ taskId: string; reason: string }[]>([]);
  return (
    <Dialog.Root open onOpenChange={(open) => (open ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog ao-cleanup-dialog">
          <Dialog.Title className="heading m-0">Clean up finished worktrees</Dialog.Title>
          <Dialog.Description className="body m-0 text-ink-muted">
            Worktrees of finished tasks with nothing uncommitted are selected. Their folders go, and
            their branches too when the box below is ticked and nothing on them is missing
            elsewhere. Others are listed so you know why they stay.
          </Dialog.Description>
          <ul className="ao-cleanup-list" aria-label="Worktrees">
            {report.map((w) => (
              <li key={w.taskId} data-unsafe={!w.safe || undefined}>
                <label className="flex min-w-0 flex-1 items-start gap-2">
                  <input
                    type="checkbox"
                    className="mt-1"
                    disabled={!w.safe}
                    checked={chosen.has(w.taskId)}
                    onChange={(e) => {
                      const next = new Set(chosen);
                      if (e.target.checked) next.add(w.taskId);
                      else next.delete(w.taskId);
                      setChosen(next);
                    }}
                  />
                  <span className="flex min-w-0 flex-col">
                    <span className="body truncate">{title(w.taskId)}</span>
                    {w.reason ? (
                      <span className="small text-ink-muted">Kept: {w.reason}</span>
                    ) : null}
                    {w.safe && !w.branchDeletable && w.uniqueCommits ? (
                      <span className="small text-ink-muted">
                        Branch kept: {w.uniqueCommits} commit(s) only on it
                      </span>
                    ) : null}
                  </span>
                </label>
                <span className="small whitespace-nowrap text-ink-muted">{bytes(w.sizeBytes)}</span>
              </li>
            ))}
          </ul>
          {skipped.length ? (
            <ul className="small m-0 pl-5 text-attention" aria-label="Skipped">
              {skipped.map((s) => (
                <li key={s.taskId}>
                  {title(s.taskId)}: {s.reason}
                </li>
              ))}
            </ul>
          ) : null}
          {remove.error ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(remove.error)}
            </p>
          ) : null}
          <label className="small flex items-start gap-2">
            <input
              type="checkbox"
              className="mt-0.5"
              checked={dropBranches}
              onChange={(e) => setDropBranches(e.target.checked)}
            />
            <span>
              Also delete their branches when they hold nothing unmerged (a branch with commits of
              its own is always kept)
            </span>
          </label>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <span className="small mr-auto text-ink-muted">
              {chosen.size} selected · {bytes(size)}
            </span>
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button
              variant="danger"
              disabled={chosen.size === 0 || remove.isPending}
              onClick={() => remove.mutate()}
            >
              {remove.isPending ? "Removing…" : `Remove ${chosen.size} worktree(s)`}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** The project's task worktrees: size, remove one, or clean up the finished ones (ADR-013). */
export function WorktreeTable({ projectId, tasks }: { projectId: string; tasks: TaskListItem[] }) {
  const navigate = useApp((s) => s.navigate);
  const report = useReport(projectId);
  const [removing, setRemoving] = useState<TaskListItem | null>(null);
  const [cleaning, setCleaning] = useState(false);
  const rows = Array.isArray(report.data) ? report.data : [];
  const info = (id: string) => rows.find((w) => w.taskId === id);
  const present = tasks.filter((t) => !t.worktreeRemovedAt);
  const total = rows.reduce((n, w) => n + (w.sizeBytes ?? 0), 0);
  const safe = rows.filter((w) => w.safe).length;
  return (
    <section aria-label="Worktrees" className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <SectionHead
          title="Worktrees"
          meta={`${present.length}${rows.length ? ` · ${bytes(total)}` : ""}`}
        />
        <div className="flex-1" />
        {safe > 0 ? (
          <Button size="sm" onClick={() => setCleaning(true)}>
            Clean up finished worktrees…
          </Button>
        ) : null}
      </div>
      {tasks.length === 0 ? (
        <p className="small m-0 text-ink-faint">
          None yet. Each task gets one on its first launch.
        </p>
      ) : (
        <div className="overflow-x-auto">
          <table className="ao-table">
            <thead>
              <tr>
                <th scope="col">Branch</th>
                <th scope="col">Task</th>
                <th scope="col">Folder</th>
                <th scope="col">Size</th>
                <th scope="col">State</th>
                <th scope="col">
                  <span className="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {tasks.map((t) => {
                const w = info(t.id);
                return (
                  <tr key={t.id}>
                    <td className="mono-small whitespace-nowrap">{t.branchName}</td>
                    <td>
                      <button
                        type="button"
                        className="ao-link flex items-center gap-2 whitespace-nowrap"
                        style={{ fontSize: 13 }}
                        onClick={() => navigate({ name: "tasks", taskId: t.id, tab: "all" })}
                      >
                        <StatusBadge status={t.status} iconOnly plain />
                        {t.title}
                      </button>
                    </td>
                    <td
                      className="mono-small max-w-[280px] truncate text-ink-muted"
                      title={t.worktreePath ?? ""}
                    >
                      {homePath(t.worktreePath)}
                    </td>
                    <td className="small whitespace-nowrap text-ink-muted">
                      {t.worktreeRemovedAt ? "" : bytes(w?.sizeBytes)}
                    </td>
                    <td className="small whitespace-nowrap text-ink-muted">
                      {t.worktreeRemovedAt
                        ? t.branchDeleted
                          ? "Removed (branch deleted)"
                          : "Removed (branch kept)"
                        : w && w.changes > 0
                          ? `${w.changes} uncommitted`
                          : "Present"}
                    </td>
                    <td className="whitespace-nowrap text-right">
                      {t.worktreeRemovedAt ? null : (
                        <Button size="sm" variant="ghost" onClick={() => setRemoving(t)}>
                          Remove…
                        </Button>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {removing ? (
        <RemoveOne task={removing} info={info(removing.id)} onClose={() => setRemoving(null)} />
      ) : null}
      {cleaning ? (
        <CleanUp
          projectId={projectId}
          tasks={tasks}
          report={rows}
          onClose={() => setCleaning(false)}
        />
      ) : null}
    </section>
  );
}
