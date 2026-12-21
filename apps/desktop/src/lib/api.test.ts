import { describe, expect, it, vi } from "vitest";

const calls: { command: string; args: unknown }[] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args?: unknown) => {
    calls.push({ command, args });
    return Promise.resolve(undefined);
  },
}));

const api = await import("./api");

describe("api command arguments", () => {
  // Tauri maps camelCase argument keys to the Rust snake_case parameters.
  it("passes the names the Rust commands expect", async () => {
    await api.addProject("/work/alpha");
    await api.listProjects();
    await api.getProject("p1");
    await api.createTask({ projectId: null, title: "t", objective: "o" });
    await api.listTasks({ statuses: ["ready"] });
    await api.getTask("t1");
    expect(calls).toEqual([
      { command: "project_add", args: { path: "/work/alpha" } },
      { command: "project_list", args: { includeArchived: false } },
      { command: "project_get", args: { projectId: "p1" } },
      { command: "task_create", args: { input: { projectId: null, title: "t", objective: "o" } } },
      { command: "task_list", args: { filters: { statuses: ["ready"] } } },
      { command: "task_get", args: { taskId: "t1" } },
    ]);
  });
});
