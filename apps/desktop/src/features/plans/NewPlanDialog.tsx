import * as Dialog from "@radix-ui/react-dialog";
import { open as openFile } from "@tauri-apps/plugin-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useApp } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import { Field } from "../../components/aaop/Layout";
import { createPlan, describeError, type Project } from "../../lib/api";
import { useProjects } from "../../lib/queries";

/** `file` relative to `root`, or null when it is outside the project. */
export function relativeTo(root: string, file: string): string | null {
  const base = root.endsWith("/") ? root : `${root}/`;
  return file.startsWith(base) ? file.slice(base.length) : null;
}

export function NewPlanDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (o: boolean) => void;
}) {
  const client = useQueryClient();
  const navigate = useApp((s) => s.navigate);
  const projects = useProjects();
  const gitProjects = (projects.data ?? []).filter((p: Project) => p.isGit && !p.archivedAt);
  const [projectId, setProjectId] = useState("");
  const [title, setTitle] = useState("");
  const [sourcePath, setSourcePath] = useState("");
  const [notes, setNotes] = useState("");
  const [maxParallel, setMaxParallel] = useState(2);
  const project = gitProjects.find((p) => p.id === projectId) ?? gitProjects[0];
  const create = useMutation({
    mutationFn: () =>
      createPlan({
        projectId: project?.id ?? "",
        title: title.trim(),
        sourcePath: sourcePath.trim(),
        notes,
        maxParallel,
      }),
    onSuccess: (plan) => {
      onOpenChange(false);
      setTitle("");
      setSourcePath("");
      setNotes("");
      navigate({ name: "plans", planId: plan.id });
    },
    onSettled: () => void client.invalidateQueries({ queryKey: ["plans"] }),
  });
  const pick = async () => {
    if (!project) return;
    const file = await openFile({
      defaultPath: project.rootPath,
      multiple: false,
      directory: false,
      filters: [{ name: "Documents", extensions: ["md", "markdown", "txt"] }],
    });
    if (typeof file !== "string") return;
    const relative = relativeTo(project.rootPath, file);
    setSourcePath(relative ?? "");
    if (!relative) create.reset();
  };
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog" style={{ width: "min(560px, 92vw)" }}>
          <Dialog.Title className="heading m-0">New plan</Dialog.Title>
          <Dialog.Description className="small m-0 text-ink-muted">
            A plan turns a design document into milestones and steps. Each step runs as a task in
            its own worktree; you approve the steps, every merge into the plan branch and every
            milestone.
          </Dialog.Description>
          {gitProjects.length === 0 ? (
            <p className="small m-0 text-attention">
              Plans need a project that is a Git repository. Add one first.
            </p>
          ) : null}
          <Field label="Project" htmlFor="plan-project">
            <select
              id="plan-project"
              className="ao-field"
              value={project?.id ?? ""}
              onChange={(e) => setProjectId(e.target.value)}
            >
              {gitProjects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </Field>
          <Field label="Title" htmlFor="plan-title">
            <input
              id="plan-title"
              className="ao-field"
              placeholder="Build AAOP v1"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
          </Field>
          <Field label="Design document" htmlFor="plan-source" hint="a file inside the project">
            <div className="flex gap-2">
              <input
                id="plan-source"
                className="ao-field flex-1"
                placeholder="TECHNICAL_DESIGN_SOLUTION.md"
                value={sourcePath}
                onChange={(e) => setSourcePath(e.target.value)}
              />
              <Button onClick={() => void pick()} disabled={!project}>
                Choose…
              </Button>
            </div>
          </Field>
          <Field label="Notes for the planning agent" htmlFor="plan-notes" hint="optional">
            <textarea
              id="plan-notes"
              className="ao-field"
              style={{ minHeight: 64, resize: "vertical" }}
              placeholder="Keep each step small enough to review in one sitting."
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
            />
          </Field>
          <Field label="Steps running at the same time" htmlFor="plan-parallel">
            <select
              id="plan-parallel"
              className="ao-field"
              value={maxParallel}
              onChange={(e) => setMaxParallel(Number(e.target.value))}
            >
              {[1, 2, 3, 4].map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
          </Field>
          {create.error ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(create.error)}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button
              variant="primary"
              disabled={!project || !title.trim() || !sourcePath.trim() || create.isPending}
              onClick={() => create.mutate()}
            >
              {create.isPending ? "Creating…" : "Create plan"}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
