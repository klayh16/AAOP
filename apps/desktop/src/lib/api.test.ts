import { describe, expect, it, vi } from "vitest";

const calls: { command: string; args: unknown }[] = [];
vi.mock("@tauri-apps/api/event", () => ({
  listen: () => Promise.resolve(() => undefined),
}));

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
    await api.launchSession({ projectId: "p1", prompt: "hi" });
    await api.interruptSession("s1");
    await api.getSessionEvents("s1", 4);
    expect(calls).toEqual([
      { command: "project_add", args: { path: "/work/alpha" } },
      { command: "project_list", args: { includeArchived: false } },
      { command: "project_get", args: { projectId: "p1" } },
      { command: "task_create", args: { input: { projectId: null, title: "t", objective: "o" } } },
      { command: "task_list", args: { filters: { statuses: ["ready"] } } },
      { command: "task_get", args: { taskId: "t1" } },
      { command: "session_launch", args: { input: { projectId: "p1", prompt: "hi" } } },
      { command: "session_interrupt", args: { sessionId: "s1" } },
      { command: "session_get_events", args: { sessionId: "s1", afterSequenceNo: 4, limit: 500 } },
    ]);
  });
});

describe("canStop", () => {
  const base = {
    controlMode: "owned_process",
    status: "running",
    capabilitiesSnapshot: { interrupt_managed_process: "supported" },
  } as unknown as import("./api").AgentSession;

  it("needs an owned, running process with the capability", () => {
    expect(api.canStop(base)).toBe(true);
    expect(api.canStop({ ...base, status: "starting" })).toBe(false);
    expect(api.canStop({ ...base, status: "completed" })).toBe(false);
    expect(api.canStop({ ...base, controlMode: "observe_only" })).toBe(false);
    expect(
      api.canStop({ ...base, capabilitiesSnapshot: { interrupt_managed_process: "unknown" } }),
    ).toBe(false);
  });
});
