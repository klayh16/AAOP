import { useMutation, useQueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { ListBox, PageHeader, SectionHead, Spacer, Title } from "../../components/aaop/Layout";
import { SessionRow, TaskRow } from "../../components/aaop/Rows";
import { StatusBadge } from "../../components/aaop/Status";
import { addProject, describeError, type Project } from "../../lib/api";
import { homePath } from "../../lib/format";
import { useProjects, useSessions, useTasks } from "../../lib/queries";
import { ObservationCard } from "./ObservationCard";
import { ApprovalRulesCard } from "../approvals/ApprovalRulesCard";
import { VerificationPresets } from "./VerificationPresets";
import { WorktreeSetupCard } from "./WorktreeSetupCard";

export function ProjectsPage({ projectId }: { projectId: string | undefined }) {
  const projects = useProjects();
  const project = projects.data?.find((p) => p.id === projectId);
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

function ProjectList() {
  const navigate = useApp((s) => s.navigate);
  const projects = useProjects();
  const tasks = useTasks();
  const add = useAddProject();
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
            <table className="ao-table">
              <thead>
                <tr>
                  <th scope="col">Name</th>
                  <th scope="col">Folder</th>
                  <th scope="col">Type</th>
                  <th scope="col">Tasks</th>
                </tr>
              </thead>
              <tbody>
                {projects.data.map((p) => (
                  <tr
                    key={p.id}
                    className="cursor-pointer hover:bg-bg-200"
                    tabIndex={0}
                    onClick={() => navigate({ name: "projects", projectId: p.id })}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") navigate({ name: "projects", projectId: p.id });
                    }}
                  >
                    <td className="font-medium">{p.name}</td>
                    <td className="mono-small text-ink-muted">{homePath(p.rootPath)}</td>
                    <td>
                      {p.isGit ? "Git: one worktree per task" : "Folder: one session at a time"}
                    </td>
                    <td>{(tasks.data ?? []).filter((t) => t.projectId === p.id).length}</td>
                  </tr>
                ))}
              </tbody>
            </table>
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
        <Button
          variant="primary"
          kbd="C"
          onClick={() => navigate({ name: "task-new", projectId: project.id })}
        >
          Create task
        </Button>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-auto">
        <div
          className="grid max-w-[1180px] items-start gap-6 p-6"
          style={{ gridTemplateColumns: "minmax(0,1fr) minmax(0,1fr)" }}
        >
          {project.isGit ? (
            <WorktreeSetupCard project={project} />
          ) : (
            <section className="ao-card" aria-label="Isolation">
              <h2 className="heading m-0">No worktrees</h2>
              <p className="small m-0 text-ink-muted">
                This folder is not a Git repository, so sessions cannot be isolated from each other.
                AAOP runs them in place and allows only one at a time. Turn it into a Git repository
                to run tasks side by side.
              </p>
            </section>
          )}
          <ObservationCard project={project} />
          <section className="col-span-full flex min-w-0 flex-col gap-2">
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
          <VerificationPresets projectId={project.id} />
          <div className="col-span-full">
            <ApprovalRulesCard key={project.id} projectId={project.id} />
          </div>
          {project.isGit ? (
            <section aria-label="Worktrees" className="col-span-full flex flex-col gap-2">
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
          <section className="col-span-full flex flex-col gap-2">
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
