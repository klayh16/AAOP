import * as Dialog from "@radix-ui/react-dialog";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useApp } from "../../app/store";
import { Button, Segmented } from "../../components/aaop/Controls";
import { Field } from "../../components/aaop/Layout";
import { createPlan, createProject, describeError, type Project } from "../../lib/api";
import { useProjects } from "../../lib/queries";
import { NoChecksWarning } from "./NoChecksWarning";

/** The file name at the end of a path. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** Adds picked files to the list, without repeating one already there. */
export function addFiles(current: string[], picked: string | string[] | null): string[] {
  if (picked === null) return current;
  const list = Array.isArray(picked) ? picked : [picked];
  return [...current, ...list.filter((p) => !current.includes(p))];
}

type ProjectMode = "existing" | "new";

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
  const [mode, setMode] = useState<ProjectMode | null>(null);
  const projectMode: ProjectMode = mode ?? (gitProjects.length ? "existing" : "new");
  const [projectId, setProjectId] = useState("");
  const [parentDir, setParentDir] = useState("");
  const [name, setName] = useState("");
  const [title, setTitle] = useState("");
  const [documents, setDocuments] = useState<string[]>([]);
  const [brief, setBrief] = useState("");
  const [maxParallel, setMaxParallel] = useState(2);
  const [reviewEnabled, setReviewEnabled] = useState(true);
  const [maxAutoRetries, setMaxAutoRetries] = useState(3);
  const [autoAcceptUnchecked, setAutoAccept] = useState(true);
  const [autoMerge, setAutoMerge] = useState(false);
  const [finalReview, setFinalReview] = useState(true);
  const [pickError, setPickError] = useState<string | null>(null);
  const project = gitProjects.find((p) => p.id === projectId) ?? gitProjects[0];
  const hasProject =
    projectMode === "existing" ? Boolean(project) : Boolean(parentDir && name.trim());
  const hasContent = documents.length > 0 || brief.trim().length > 0;
  const newPath = parentDir && name.trim() ? `${parentDir.replace(/\/$/, "")}/${name.trim()}` : "";

  const create = useMutation({
    meta: { success: "Plan created" },
    mutationFn: async () => {
      const target =
        projectMode === "new" ? await createProject(parentDir, name.trim()) : (project as Project);
      return createPlan({
        projectId: target.id,
        title: title.trim(),
        documents,
        brief,
        maxParallel,
        maxAutoRetries,
        reviewEnabled,
        autoAcceptUnchecked,
        autoMerge,
        finalReview,
      });
    },
    onSuccess: (plan) => {
      onOpenChange(false);
      setTitle("");
      setDocuments([]);
      setBrief("");
      setName("");
      navigate({ name: "plans", planId: plan.id });
    },
    onSettled: () => void client.invalidateQueries(),
  });

  const pick = async (what: "files" | "folder") => {
    setPickError(null);
    try {
      if (what === "files") {
        const picked = await openDialog({ multiple: true, directory: false });
        setDocuments((current) => addFiles(current, picked));
      } else {
        const picked = await openDialog({ multiple: false, directory: true });
        if (typeof picked === "string") setParentDir(picked);
      }
    } catch (error) {
      setPickError(describeError(error));
    }
  };

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog" style={{ width: "min(620px, 92vw)" }}>
          <Dialog.Title className="heading m-0">New plan</Dialog.Title>
          <Dialog.Description className="small m-0 text-ink-muted">
            A plan turns your documents or description into milestones and steps. Each step runs as
            a task in its own worktree; you approve the steps, every merge into the plan branch and
            every milestone.
          </Dialog.Description>

          <Field label="Project">
            <Segmented
              label="Project"
              value={projectMode}
              onChange={(value) => setMode(value)}
              options={[
                { value: "existing", label: "Existing project" },
                { value: "new", label: "New project" },
              ]}
            />
          </Field>
          {projectMode === "existing" ? (
            gitProjects.length === 0 ? (
              <p className="small m-0 text-attention">
                No Git project yet. Choose New project, or add a Git repository in Projects.
              </p>
            ) : (
              <select
                aria-label="Existing project"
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
            )
          ) : (
            <div className="flex flex-col gap-2">
              <div className="flex gap-2">
                <input
                  aria-label="Parent folder"
                  className="ao-field flex-1"
                  placeholder="Where to create it"
                  value={parentDir}
                  readOnly
                />
                <Button onClick={() => void pick("folder")}>Choose folder…</Button>
              </div>
              <input
                aria-label="Project name"
                className="ao-field"
                placeholder="word-app"
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
              <p className="small m-0 text-ink-faint">
                {newPath
                  ? `AAOP creates ${newPath} as a new Git repository; the agents build it from there.`
                  : "AAOP creates a new folder with an empty Git repository; the agents build it from there."}
              </p>
            </div>
          )}

          <NoChecksWarning
            projectId={projectMode === "existing" ? project?.id : undefined}
            newProject={projectMode === "new"}
          />
          <Field label="Title" htmlFor="plan-title">
            <input
              id="plan-title"
              className="ao-field"
              placeholder="Build the first version"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
          </Field>

          <section className="flex flex-col gap-2" aria-label="What to build">
            <div className="flex items-baseline gap-2">
              <span className="label text-ink">What to build</span>
              <span className="small text-ink-faint">documents, a description, or both</span>
            </div>
            <div className="flex flex-col gap-2 rounded-md border border-line p-3">
              <div className="flex items-center gap-2">
                <span className="label text-ink-muted">Documents</span>
                <div className="flex-1" />
                <Button size="sm" onClick={() => void pick("files")}>
                  Import files…
                </Button>
              </div>
              {documents.length ? (
                <ul className="m-0 flex list-none flex-col gap-1 p-0" aria-label="Documents">
                  {documents.map((d) => (
                    <li key={d} className="flex items-center gap-2">
                      <span className="mono small truncate" title={d}>
                        {baseName(d)}
                      </span>
                      <span className="small min-w-0 flex-1 truncate text-ink-faint">{d}</span>
                      <Button
                        size="sm"
                        variant="ghost"
                        aria-label={`Remove ${baseName(d)}`}
                        onClick={() => setDocuments(documents.filter((x) => x !== d))}
                      >
                        Remove
                      </Button>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="small m-0 text-ink-faint">
                  Design documents, specs or notes, from anywhere. They are copied to docs/plan/ on
                  the plan branch, so every step can read them.
                </p>
              )}
            </div>
            <label className="flex flex-col gap-1">
              <span className="label text-ink-muted">Describe it</span>
              <textarea
                aria-label="Describe it"
                className="ao-field"
                style={{ minHeight: 110, resize: "vertical" }}
                placeholder="A to-do list web app: add, edit and tick off items, stored locally. Keep each step small enough to review in one sitting."
                value={brief}
                onChange={(e) => setBrief(e.target.value)}
              />
            </label>
          </section>

          <div className="grid grid-cols-2 gap-3">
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
            <Field label="Automatic retries per step" htmlFor="plan-retries">
              <select
                id="plan-retries"
                className="ao-field"
                value={maxAutoRetries}
                onChange={(e) => setMaxAutoRetries(Number(e.target.value))}
              >
                {[0, 1, 2, 3, 4, 5].map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </select>
            </Field>
          </div>
          <label className="flex items-start gap-2">
            <input
              type="checkbox"
              className="mt-1"
              checked={reviewEnabled}
              onChange={(e) => setReviewEnabled(e.target.checked)}
            />
            <span className="flex flex-col">
              <span className="body">Review each step with a reviewer agent</span>
              <span className="small text-ink-faint">
                After a step's checks pass, a read-only Claude Code agent reviews the changes. If it
                asks for changes, the step's agent fixes them (within the retries above) before you
                merge.
              </span>
            </span>
          </label>
          <label className="flex items-start gap-2">
            <input
              type="checkbox"
              className="mt-1"
              checked={autoAcceptUnchecked}
              onChange={(e) => setAutoAccept(e.target.checked)}
            />
            <span className="flex flex-col">
              <span className="body">Accept steps without checks automatically</span>
              <span className="small text-ink-faint">
                When the project has no checks, a step the reviewer approved counts as accepted.
              </span>
            </span>
          </label>
          <label className="flex items-start gap-2">
            <input
              type="checkbox"
              className="mt-1"
              checked={autoMerge}
              onChange={(e) => setAutoMerge(e.target.checked)}
            />
            <span className="flex flex-col">
              <span className="body">Merge automatically</span>
              <span className="small text-ink-faint">
                Ready steps merge and milestones are approved without you. AAOP still stops at a
                conflict or when the plan branch fails its checks. You can change this later in the
                plan&apos;s Settings.
              </span>
            </span>
          </label>
          <label className="flex items-start gap-2">
            <input
              type="checkbox"
              className="mt-1"
              checked={finalReview}
              onChange={(e) => setFinalReview(e.target.checked)}
            />
            <span className="flex flex-col">
              <span className="body">Final review by you</span>
              <span className="small text-ink-faint">
                The last milestone always waits for you, even when merging automatically, so the
                plan is done only when you say so.
              </span>
            </span>
          </label>

          {pickError || create.error ? (
            <p role="alert" className="small m-0 text-failed">
              {pickError ?? describeError(create.error)}
            </p>
          ) : null}
          <div className="flex items-center justify-end gap-2">
            {!hasContent ? (
              <span className="small mr-auto text-ink-faint">
                Import a document or describe what to build.
              </span>
            ) : null}
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button
              variant="primary"
              disabled={!hasProject || !title.trim() || !hasContent || create.isPending}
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
