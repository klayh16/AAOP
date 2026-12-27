import { useMutation, useQueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { ListBox, PageHeader, SectionHead, Spacer, Title } from "../../components/aaop/Layout";
import { SessionRow, TaskRow } from "../../components/aaop/Rows";
import { StatusBadge } from "../../components/aaop/Status";
import {
  addProject,
  describeError,
  MAX_PINNED_PROJECTS,
  setProjectPinned,
  type Project,
} from "../../lib/api";
import { ago, homePath } from "../../lib/format";
import { useProjects, useSessions, useTasks } from "../../lib/queries";
import { ProjectSettingsPage } from "./ProjectSettingsPage";

export function ProjectsPage({
  projectId,
  view,
}: {
  projectId: string | undefined;
  view?: "settings" | undefined;
}) {
  const projects = useProjects();
  const project = projects.data?.find((p) => p.id === projectId);
  if (projectId && project && view === "settings") {
    return <ProjectSettingsPage key={project.id} project={project} />;
  }
  if (projectId && project) return <ProjectDetail project={project} />;
  return <ProjectList />;
}

function useAddProject() {
  const client = useQueryClient();
  const navigate = useApp((s) => s.navigate);
  return useMutation({
    meta: { success: (data) => (data ? "Project added" : null) },
    mutationFn: async () => {
      const dir = await open({
        directory: true,
        multiple: false,
        title: "Choose a project folder",
      });
      return typeof dir === "string" ? addProject(dir) : null;
    },
    onSuccess: (project) => {
      void client.invalidateQueries();
      if (project) navigate({ name: "projects", projectId: project.id });
    },
  });
}

/** Task states that are still in motion or waiting for the user. */
const OPEN_TASK = new Set([
  "queued",
  "running",
  "waiting_for_input",
  "waiting_for_approval",
  "verifying",
]);

function usePin() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, pinned }: { id: string; pinned: boolean }) => setProjectPinned(id, pinned),
    meta: {
      success: (data) => {
        const p = data as Project;
        return p.pinnedAt ? `Pinned ${p.name}` : `Unpinned ${p.name}`;
      },
    },
    onSettled: () => void client.invalidateQueries({ queryKey: ["projects"] }),
  });
}

function StarIcon({ filled }: { filled: boolean }) {
  return (
    <svg width={14} height={14} viewBox="0 0 16 16" aria-hidden="true">
      <path
        d="M8 1.6l1.95 3.95 4.36.63-3.15 3.08.74 4.34L8 11.55 4.1 13.6l.74-4.34L1.69 6.18l4.36-.63L8 1.6Z"
        fill={filled ? "currentColor" : "none"}
        stroke="currentColor"
        strokeWidth={1.2}
        strokeLinejoin="round"
      />
    </svg>
  );
}

/** Pin or unpin; at the limit, unpinned projects cannot be pinned. */
function PinButton({
  project,
  pinnedCount,
  label = false,
}: {
  project: Project;
  pinnedCount: number;
  label?: boolean;
}) {
  const pin = usePin();
  const pinned = project.pinnedAt !== null;
  const full = !pinned && pinnedCount >= MAX_PINNED_PROJECTS;
  const title = full
    ? `You can pin up to ${MAX_PINNED_PROJECTS} projects`
    : pinned
      ? `Unpin ${project.name}`
      : `Pin ${project.name} to the top`;
  const onClick = (e: React.MouseEvent) => {
    e.stopPropagation();
    pin.mutate({ id: project.id, pinned: !pinned });
  };
  if (label) {
    return (
      <Button disabled={full || pin.isPending} title={title} onClick={onClick}>
        <span className="ao-star" data-pinned={pinned || undefined}>
          <StarIcon filled={pinned} />
        </span>
        {pinned ? "Unpin" : "Pin"}
      </Button>
    );
  }
  return (
    <button
      type="button"
      className="ao-pin"
      data-pinned={pinned || undefined}
      aria-pressed={pinned}
      aria-label={title}
      title={title}
      disabled={full || pin.isPending}
      onClick={onClick}
      onKeyDown={(e) => e.stopPropagation()}
    >
      <StarIcon filled={pinned} />
    </button>
  );
}

function ProjectList() {
  const navigate = useApp((s) => s.navigate);
  const projects = useProjects();
  const tasks = useTasks();
  const add = useAddProject();
  const pinnedCount = (projects.data ?? []).filter((p) => p.pinnedAt).length;
  return (
    <>
      <PageHeader>
        <Title>Projects</Title>
        <Spacer />
        <Button variant="primary" disabled={add.isPending} onClick={() => add.mutate()}>
          Add project folder…
        </Button>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-auto">
        <div className="flex max-w-[1180px] flex-col gap-4 p-6">
          {add.isError ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(add.error)}
            </p>
          ) : null}
          <QueryState query={projects} what="projects" />
          {projects.data && projects.data.length === 0 ? (
            <EmptyState
              title="No projects yet"
              body="A project is a folder on this Mac, usually a Git repository. Tasks in a Git project each get their own worktree, so agents never edit the same files."
              action={<Button onClick={() => add.mutate()}>Add project folder…</Button>}
            />
          ) : null}
          {projects.data && projects.data.length > 0 ? (
            <div className="ao-project-table">
              <table className="ao-table">
                <thead>
                  <tr>
                    <th scope="col" className="ao-pin-col">
                      <span className="sr-only">Pinned</span>
                    </th>
                    <th scope="col">Name</th>
                    <th scope="col" className="ao-project-folder">
                      Folder
                    </th>
                    <th scope="col">Last activity</th>
                    <th scope="col">Tasks</th>
                  </tr>
                </thead>
                <tbody>
                  {projects.data.map((p) => {
                    const own = (tasks.data ?? []).filter((t) => t.projectId === p.id);
                    const open = own.filter((t) => OPEN_TASK.has(t.status)).length;
                    return (
                      <tr
                        key={p.id}
                        className="cursor-pointer hover:bg-bg-200"
                        tabIndex={0}
                        onClick={() => navigate({ name: "projects", projectId: p.id })}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") navigate({ name: "projects", projectId: p.id });
                        }}
                      >
                        <td className="ao-pin-col">
                          <PinButton project={p} pinnedCount={pinnedCount} />
                        </td>
                        <td className="font-medium">
                          <span className="ao-project-name">
                            <span className="truncate" title={p.name}>
                              {p.name}
                            </span>
                            {p.isGit ? null : (
                              <span
                                className="ao-chip"
                                title="Not a Git repository: one session at a time, in the folder itself"
                              >
                                Not Git
                              </span>
                            )}
                          </span>
                        </td>
                        <td className="ao-project-folder mono-small text-ink-muted">
                          <span className="block truncate" title={homePath(p.rootPath)}>
                            {homePath(p.rootPath)}
                          </span>
                        </td>
                        <td
                          className="whitespace-nowrap text-ink-muted"
                          title={
                            p.lastActivityAt
                              ? new Date(p.lastActivityAt).toLocaleString()
                              : undefined
                          }
                        >
                          {p.lastActivityAt ? `${ago(p.lastActivityAt)} ago` : "—"}
                        </td>
                        <td className="whitespace-nowrap">
                          {own.length}
                          {open > 0 ? (
                            <span className="text-ink-muted"> · {open} active</span>
                          ) : null}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          ) : null}
        </div>
      </div>
    </>
  );
}

function ProjectDetail({ project }: { project: Project }) {
  const navigate = useApp((s) => s.navigate);
  const tasks = useTasks({ projectId: project.id });
  const sessions = useSessions({ projectId: project.id });
  const worktrees = (tasks.data ?? []).filter((t) => t.worktreePath);
  const projects = useProjects();
  const pinnedCount = (projects.data ?? []).filter((p) => p.pinnedAt).length;
  return (
    <>
      <PageHeader>
        <button type="button" className="ao-link" onClick={() => navigate({ name: "projects" })}>
          Projects
        </button>
        <span className="small text-ink-faint">/</span>
        <Title>{project.name}</Title>
        <span className="mono-small truncate text-ink-faint">
          {homePath(project.rootPath)} · {project.isGit ? "Git" : "Not a Git repository"}
        </span>
        <Spacer />
        <PinButton project={project} pinnedCount={pinnedCount} label />
        <Button
          onClick={() => navigate({ name: "projects", projectId: project.id, view: "settings" })}
        >
          Settings
        </Button>
        <Button
          variant="primary"
          kbd="C"
          onClick={() => navigate({ name: "task-new", projectId: project.id })}
        >
          Create task
        </Button>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-auto">
        <div className="flex max-w-[1180px] flex-col gap-6 p-6">
          {project.isGit ? null : (
            <section className="ao-card" aria-label="Isolation">
              <h2 className="heading m-0">No worktrees</h2>
              <p className="ao-prose small m-0 text-ink-muted">
                This folder is not a Git repository, so sessions cannot be isolated from each other.
                AAOP runs them in place and allows only one at a time. Turn it into a Git repository
                to run tasks side by side.
              </p>
            </section>
          )}
          <section className="flex min-w-0 flex-col gap-2">
            <SectionHead title="Tasks" meta={tasks.data?.length ?? ""} />
            {tasks.data && tasks.data.length === 0 ? (
              <EmptyState title="No tasks in this project" />
            ) : (
              <ListBox label="Project tasks">
                {(tasks.data ?? []).map((t) => (
                  <TaskRow
                    key={t.id}
                    task={t}
                    onOpen={() => navigate({ name: "tasks", taskId: t.id, tab: "all" })}
                  />
                ))}
              </ListBox>
            )}
          </section>
          {project.isGit ? (
            <section aria-label="Worktrees" className="flex flex-col gap-2">
              <SectionHead
                title="Worktrees"
                meta={`${worktrees.filter((t) => !t.worktreeRemovedAt).length} · removing one never deletes its branch; uncommitted changes need a second confirmation`}
              />
              {worktrees.length === 0 ? (
                <p className="small m-0 text-ink-faint">
                  None yet. Each task gets one on its first launch.
                </p>
              ) : (
                <table className="ao-table">
                  <thead>
                    <tr>
                      <th scope="col">Branch</th>
                      <th scope="col">Task</th>
                      <th scope="col">Folder</th>
                      <th scope="col">State</th>
                    </tr>
                  </thead>
                  <tbody>
                    {worktrees.map((t) => (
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
                          className="mono-small max-w-[320px] truncate text-ink-muted"
                          title={t.worktreePath ?? ""}
                        >
                          {homePath(t.worktreePath)}
                        </td>
                        <td className="small whitespace-nowrap text-ink-muted">
                          {t.worktreeRemovedAt ? "Removed (branch kept)" : "Present"}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </section>
          ) : null}
          <section className="flex flex-col gap-2">
            <SectionHead title="Sessions" meta={sessions.data?.length ?? ""} />
            {sessions.data && sessions.data.length === 0 ? (
              <p className="small m-0 text-ink-faint">No sessions yet.</p>
            ) : (
              <ListBox label="Project sessions">
                {(sessions.data ?? []).map((s) => (
                  <SessionRow
                    key={s.id}
                    session={s}
                    onOpen={() => navigate({ name: "sessions", sessionId: s.id, tab: "all" })}
                  />
                ))}
              </ListBox>
            )}
          </section>
        </div>
      </div>
    </>
  );
}
