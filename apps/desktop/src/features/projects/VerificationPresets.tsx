import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { ConfirmDialog } from "../../components/aaop/ConfirmDialog";
import { Button } from "../../components/aaop/Controls";
import { QueryState } from "../../components/aaop/EmptyState";
import { Field } from "../../components/aaop/Layout";
import {
  deleteVerificationCommand,
  describeError,
  saveVerificationCommand,
  type RunAt,
  type VerificationCommand,
} from "../../lib/api";
import { usePresets } from "../../lib/queries";

interface Draft {
  id: string | null;
  name: string;
  executable: string;
  args: string;
  relativeCwd: string;
  minutes: string;
  required: boolean;
  runAt: RunAt;
}

const EMPTY: Draft = {
  id: null,
  name: "",
  executable: "",
  args: "",
  relativeCwd: ".",
  minutes: "10",
  required: true,
  runAt: "every_step",
};

function toDraft(c: VerificationCommand): Draft {
  return {
    id: c.id,
    name: c.name,
    executable: c.executable,
    args: c.args.join(" "),
    relativeCwd: c.relativeCwd,
    minutes: String(Math.round(c.timeoutSeconds / 60) || 1),
    required: c.required,
    runAt: c.runAt,
  };
}

/** Checks that prove a task done (TDS §11.2): executable and arguments, never a shell line. */
export function VerificationPresets({ projectId }: { projectId: string }) {
  const client = useQueryClient();
  const presets = usePresets(projectId);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [deleting, setDeleting] = useState<VerificationCommand | null>(null);
  const save = useMutation({
    meta: { success: "Check saved" },
    mutationFn: (d: Draft) =>
      saveVerificationCommand(projectId, {
        id: d.id,
        name: d.name.trim(),
        executable: d.executable.trim(),
        args: d.args.split(/\s+/).filter(Boolean),
        relativeCwd: d.relativeCwd.trim() || ".",
        timeoutSeconds: Math.round(Number(d.minutes) * 60),
        required: d.required,
        runAt: d.runAt,
      }),
    onSuccess: () => setDraft(null),
    onSettled: () => void client.invalidateQueries(),
  });
  const remove = useMutation({
    meta: { success: "Check removed" },
    mutationFn: (id: string) => deleteVerificationCommand(id),
    onSuccess: () => setDeleting(null),
    onSettled: () => void client.invalidateQueries(),
  });

  return (
    <section aria-label="Verification presets" className="ao-card">
      <div className="flex items-center gap-2">
        <h2 className="heading m-0">Verification presets</h2>
        <div className="flex-1" />
        <Button size="sm" onClick={() => setDraft({ ...EMPTY })}>
          Add preset
        </Button>
      </div>
      <p className="ao-prose small m-0 text-ink-muted">
        Run in the task&apos;s worktree when the agent finishes. Executable and arguments are stored
        separately, never as a shell line.
      </p>
      <QueryState query={presets} what="presets" />
      {presets.data && presets.data.length === 0 && !draft ? (
        <p className="small m-0 text-ink-faint">
          None yet. Without presets tasks end as completed but unverified; add one such as{" "}
          <span className="mono-small">pnpm test</span>.
        </p>
      ) : null}
      {presets.data && presets.data.length > 0 ? (
        <div className="overflow-x-auto">
          <table className="ao-table">
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Executable</th>
                <th scope="col">Arguments</th>
                <th scope="col">Folder</th>
                <th scope="col">Timeout</th>
                <th scope="col">Required</th>
                <th scope="col">Runs</th>
                <th scope="col" />
              </tr>
            </thead>
            <tbody>
              {presets.data.map((p) => (
                <tr key={p.id}>
                  <td className="font-medium">{p.name}</td>
                  <td className="mono">{p.executable}</td>
                  <td className="mono">{JSON.stringify(p.args)}</td>
                  <td className="mono-small text-ink-muted">{p.relativeCwd}</td>
                  <td>{Math.round(p.timeoutSeconds / 60) || "<1"} min</td>
                  <td>{p.required ? "Yes" : "No"}</td>
                  <td className="whitespace-nowrap">
                    {p.runAt === "milestone_gate" ? "Milestone gates" : "Every step"}
                  </td>
                  <td className="whitespace-nowrap text-right">
                    <Button size="sm" variant="ghost" onClick={() => setDraft(toDraft(p))}>
                      Edit
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => setDeleting(p)}>
                      Delete
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
      {draft ? (
        <form
          className="ao-card"
          onSubmit={(e) => {
            e.preventDefault();
            save.mutate(draft);
          }}
        >
          <h3 className="heading m-0">{draft.id ? `Edit ${draft.name}` : "New preset"}</h3>
          <div className="grid gap-3" style={{ gridTemplateColumns: "160px 160px minmax(0,1fr)" }}>
            <Field label="Name" htmlFor="vp-name">
              <input
                id="vp-name"
                className="ao-field"
                placeholder="tests"
                value={draft.name}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              />
            </Field>
            <Field label="Executable" htmlFor="vp-exe">
              <input
                id="vp-exe"
                className="ao-field mono"
                placeholder="pnpm"
                value={draft.executable}
                onChange={(e) => setDraft({ ...draft, executable: e.target.value })}
              />
            </Field>
            <Field
              label="Arguments"
              htmlFor="vp-args"
              hint="split on spaces; quotes are not interpreted"
            >
              <input
                id="vp-args"
                className="ao-field mono"
                placeholder="test --run"
                value={draft.args}
                onChange={(e) => setDraft({ ...draft, args: e.target.value })}
              />
            </Field>
          </div>
          <div
            className="grid items-end gap-3"
            style={{ gridTemplateColumns: "minmax(0,1fr) 120px auto" }}
          >
            <Field label="Folder" htmlFor="vp-cwd" hint="relative to the worktree">
              <input
                id="vp-cwd"
                className="ao-field mono"
                value={draft.relativeCwd}
                onChange={(e) => setDraft({ ...draft, relativeCwd: e.target.value })}
              />
            </Field>
            <Field label="Timeout (min)" htmlFor="vp-timeout">
              <input
                id="vp-timeout"
                className="ao-field"
                inputMode="numeric"
                value={draft.minutes}
                onChange={(e) => setDraft({ ...draft, minutes: e.target.value })}
              />
            </Field>
            <label className="small flex items-center gap-2 pb-2">
              <input
                type="checkbox"
                checked={draft.required}
                onChange={(e) => setDraft({ ...draft, required: e.target.checked })}
              />
              Required for success
            </label>
          </div>
          <Field label="Runs" htmlFor="vp-run-at">
            <select
              id="vp-run-at"
              className="ao-field"
              value={draft.runAt}
              onChange={(e) => setDraft({ ...draft, runAt: e.target.value as RunAt })}
            >
              <option value="every_step">Every step and task</option>
              <option value="milestone_gate">Plan milestone gates only (slow, end-to-end)</option>
            </select>
          </Field>
          <p className="small m-0 text-ink-faint">
            Milestone gates only suits slow end-to-end tests (Playwright, Maestro, Detox): plan
            steps skip it, and the plan branch runs it at each milestone. Tasks outside plans run
            every check.
          </p>
          {save.isError ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(save.error)}
            </p>
          ) : null}
          <div className="flex gap-2">
            <Button type="submit" variant="primary" size="sm" disabled={save.isPending}>
              Save preset
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setDraft(null)}>
              Cancel
            </Button>
          </div>
        </form>
      ) : null}
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(o) => {
          if (!o) setDeleting(null);
        }}
        title={`Delete the ${deleting?.name ?? ""} preset?`}
        body="Past runs keep their record. Tasks will no longer run this check."
        confirmLabel="Delete preset"
        danger
        busy={remove.isPending}
        onConfirm={() => deleting && remove.mutate(deleting.id)}
      />
    </section>
  );
}
