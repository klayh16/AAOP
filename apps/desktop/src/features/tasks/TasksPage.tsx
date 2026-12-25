import { ResizablePane } from "../../components/aaop/ResizablePane";
import { useApp, type TaskListTab } from "../../app/store";
import { Button, Segmented } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { Spacer, Title } from "../../components/aaop/Layout";
import { TaskListHeader, TaskRow } from "../../components/aaop/Rows";
import type { TaskListItem } from "../../lib/api";
import { useTasks } from "../../lib/queries";
import { ATTENTION_TASK_STATUSES, DONE_TASK_STATUSES, includes } from "../../lib/status";
import { TaskDetail } from "./TaskDetail";

export function filterTasks(tasks: TaskListItem[], tab: TaskListTab): TaskListItem[] {
  switch (tab) {
    case "attention":
      return tasks.filter((t) => includes(ATTENTION_TASK_STATUSES, t.status));
    case "done":
      return tasks.filter((t) => includes(DONE_TASK_STATUSES, t.status));
    case "active":
      return tasks.filter(
        (t) =>
          !includes(DONE_TASK_STATUSES, t.status) && !includes(ATTENTION_TASK_STATUSES, t.status),
      );
    case "all":
      return tasks;
  }
}

export function TasksPage({ taskId, tab }: { taskId: string | undefined; tab: TaskListTab }) {
  const navigate = useApp((s) => s.navigate);
  const tasks = useTasks();
  const all = tasks.data ?? [];
  const shown = filterTasks(all, tab);
  const count = (t: TaskListTab) => filterTasks(all, t).length;
  const selected = taskId ?? shown[0]?.id;

  return (
    <div className="flex min-h-0 flex-1">
      <ResizablePane
        storageKey="tasks"
        defaultWidth={600}
        max={960}
        label="Task list"
        className="border-r border-line bg-bg-100"
      >
        <header className="flex h-12 flex-none items-center gap-2 border-b border-line px-4">
          <Title>Tasks</Title>
          <Spacer />
          <Button variant="primary" kbd="C" onClick={() => navigate({ name: "task-new" })}>
            Create task
          </Button>
        </header>
        <div className="border-b border-line px-4 py-2">
          <Segmented
            label="Task filter"
            value={tab}
            onChange={(value) => navigate({ name: "tasks", tab: value })}
            options={[
              { value: "active", label: `Active · ${count("active")}` },
              { value: "attention", label: `Needs attention · ${count("attention")}` },
              { value: "done", label: `Done · ${count("done")}` },
              { value: "all", label: `All · ${all.length}` },
            ]}
          />
        </div>
        <div className="min-h-0 flex-1 overflow-auto">
          <QueryState query={tasks} what="tasks" />
          {tasks.data && all.length === 0 ? (
            <div className="p-4">
              <EmptyState
                title="No tasks yet"
                body="A task is the contract for one piece of work: the objective, the constraints and how success is checked."
                action={
                  <Button variant="primary" onClick={() => navigate({ name: "task-new" })}>
                    Create task
                  </Button>
                }
              />
            </div>
          ) : tasks.data && shown.length === 0 ? (
            <p className="small p-4 text-ink-faint">No tasks in this list.</p>
          ) : (
            <div role="grid" aria-label="Tasks" className="ao-task-list">
              <TaskListHeader />
              {shown.map((t) => (
                <TaskRow
                  key={t.id}
                  task={t}
                  selected={t.id === selected}
                  onOpen={() => navigate({ name: "tasks", taskId: t.id, tab })}
                />
              ))}
            </div>
          )}
        </div>
      </ResizablePane>
      <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
        {selected ? (
          <TaskDetail key={selected} taskId={selected} />
        ) : (
          <div className="p-6">
            <EmptyState
              title="Select a task"
              body="Its contract, sessions, activity and changes appear here."
            />
          </div>
        )}
      </div>
    </div>
  );
}
