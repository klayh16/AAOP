import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { TaskListItem, WorktreeInfo } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { bytes, WorktreeTable } from "./WorktreeTable";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));

function wrap(children: ReactNode) {
  return (
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      {children}
    </QueryClientProvider>
  );
}

const task = (id: string, extra: Partial<TaskListItem> = {}) =>
  ({
    id,
    title: `Task ${id}`,
    status: "succeeded",
    branchName: `aaop/${id}`,
    worktreePath: `/data/worktrees/p/${id}`,
    worktreeRemovedAt: null,
    ...extra,
  }) as unknown as TaskListItem;

const MB = 1024 * 1024;
const report: WorktreeInfo[] = [
  {
    taskId: "a",
    sizeBytes: 812 * MB,
    changes: 0,
    safe: true,
    reason: null,
    uniqueCommits: 0,
    branchDeletable: true,
  },
  {
    taskId: "b",
    sizeBytes: 400 * MB,
    changes: 0,
    safe: true,
    reason: null,
    uniqueCommits: 0,
    branchDeletable: true,
  },
  {
    taskId: "c",
    sizeBytes: 300 * MB,
    changes: 2,
    safe: false,
    reason: "2 uncommitted change(s)",
    uniqueCommits: 0,
    branchDeletable: true,
  },
];
const tasks = [
  task("a"),
  task("b"),
  task("c"),
  task("d", { worktreeRemovedAt: "2026-12-28T00:00:00Z" }),
];

beforeEach(() => {
  ipc.reset();
  ipc.respond = (command, args) => {
    if (command === "project_worktree_report") return Promise.resolve(report);
    if (command === "project_remove_worktrees")
      return Promise.resolve({
        removed: (args as { taskIds: string[] }).taskIds,
        skipped: [],
      });
    if (command === "task_remove_worktree") return Promise.resolve(tasks[2]);
    return Promise.resolve([]);
  };
});
afterEach(() => cleanup());

describe("worktrees of a project", () => {
  it("formats sizes", () => {
    expect(bytes(null)).toBe("—");
    expect(bytes(812 * MB)).toBe("812 MB");
    expect(bytes(1.4 * 1024 * MB)).toBe("1.4 GB");
  });

  it("shows sizes and removes one, asking twice for uncommitted changes", async () => {
    render(wrap(<WorktreeTable projectId="p1" tasks={tasks} />));
    expect(await screen.findByText("812 MB")).toBeInTheDocument();
    expect(screen.getByText("Removed (branch kept)")).toBeInTheDocument();
    expect(screen.getByText("2 uncommitted")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Remove…" })).toHaveLength(3);
    const row = screen.getByText("Task c").closest("tr") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: "Remove…" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/2 uncommitted change\(s\)/)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Remove and lose 2 change(s)" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "task_remove_worktree")?.args).toEqual({
        taskId: "c",
        force: true,
        deleteBranch: true,
      }),
    );
  });

  it("cleans up the finished ones, preselected, and keeps the rest", async () => {
    render(wrap(<WorktreeTable projectId="p1" tasks={tasks} />));
    fireEvent.click(await screen.findByRole("button", { name: "Clean up finished worktrees…" }));
    const dialog = await screen.findByRole("dialog");
    const boxes = within(within(dialog).getByRole("list", { name: "Worktrees" })).getAllByRole(
      "checkbox",
    );
    expect(boxes.map((b) => (b as HTMLInputElement).checked)).toEqual([true, true, false]);
    expect(boxes[2]).toBeDisabled();
    expect(within(dialog).getByText("Kept: 2 uncommitted change(s)")).toBeInTheDocument();
    expect(within(dialog).getByText("2 selected · 1.2 GB")).toBeInTheDocument();
    fireEvent.click(boxes[1] as HTMLElement);
    expect(within(dialog).getByText("1 selected · 812 MB")).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Remove 1 worktree(s)" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "project_remove_worktrees")?.args).toEqual({
        projectId: "p1",
        taskIds: ["a"],
        deleteBranches: true,
      }),
    );
  });

  it("keeps a branch that has commits of its own, and says so", async () => {
    const first = report[0] as WorktreeInfo;
    report[0] = { ...first, uniqueCommits: 2, branchDeletable: false };
    render(wrap(<WorktreeTable projectId="p1" tasks={tasks} />));
    const row = (await screen.findByText("Task a")).closest("tr") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: "Remove…" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/2 commit\(s\) are only on it/)).toBeInTheDocument();
    expect(within(dialog).queryByRole("checkbox")).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: "Remove worktree" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "task_remove_worktree")?.args).toEqual({
        taskId: "a",
        force: false,
        deleteBranch: false,
      }),
    );
    report[0] = first;
  });
});
