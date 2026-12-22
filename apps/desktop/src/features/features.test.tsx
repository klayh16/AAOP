import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { keys, subscribeLiveUpdates } from "../lib/queries";
import { session, task } from "../test/fixtures";
import { ipc } from "../test/tauri-mock";
import { sessionActions } from "./sessions/SessionDetail";
import { filterTasks } from "./tasks/TasksPage";
import { TaskDetail } from "./tasks/TaskDetail";

vi.mock("@tauri-apps/api/core", async () => import("../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../test/tauri-mock"));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: () => Promise.resolve(null) }));

function client() {
  return new QueryClient({ defaultOptions: { queries: { retry: false, refetchInterval: false } } });
}

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("task detail", () => {
  it("keeps the contract visible while the task runs", async () => {
    ipc.respond = (command) => {
      if (command === "task_get") return Promise.resolve(task({ status: "running" }));
      if (command === "task_get_diff")
        return Promise.resolve({ baseRef: "7d1e09a", files: [], patch: "", truncated: false });
      return Promise.resolve([]);
    };
    render(
      <QueryClientProvider client={client()}>
        <TaskDetail taskId="t1" />
      </QueryClientProvider>,
    );
    expect(await screen.findByRole("region", { name: "Contract" })).toBeInTheDocument();
    expect(screen.getByText("Users land on /dashboard after SSO.")).toBeInTheDocument();
    expect(screen.getByText("Do not modify unrelated files.")).toBeInTheDocument();
    expect(screen.getByText("The auth e2e test passes.")).toBeInTheDocument();
    expect(screen.getAllByText("aaop/fix-login-00a001").length).toBeGreaterThan(0);
    // A running task is not launchable; nothing offers to launch it again.
    expect(screen.queryByRole("button", { name: /Launch/ })).toBeNull();
  });

  it("offers a relaunch for a blocked task and shows why it is blocked", async () => {
    ipc.respond = (command) => {
      if (command === "task_get") {
        return Promise.resolve(
          task({
            status: "blocked",
            statusReason: "worktree_setup_failed: false exited with code 1",
          }),
        );
      }
      return Promise.resolve([]);
    };
    render(
      <QueryClientProvider client={client()}>
        <TaskDetail taskId="t1" />
      </QueryClientProvider>,
    );
    expect(await screen.findByRole("button", { name: "Launch again…" })).toBeInTheDocument();
    expect(screen.getByText(/false exited with code 1/)).toBeInTheDocument();
  });
});

describe("task list filters", () => {
  it("splits active, attention and done work", () => {
    const all = [
      task({ id: "a", status: "running" }),
      task({ id: "b", status: "blocked" }),
      task({ id: "c", status: "completed_unverified" }),
      task({ id: "d", status: "succeeded" }),
      task({ id: "e", status: "draft" }),
    ];
    expect(filterTasks(all, "active").map((t) => t.id)).toEqual(["a", "e"]);
    expect(filterTasks(all, "attention").map((t) => t.id)).toEqual(["b", "c"]);
    expect(filterTasks(all, "done").map((t) => t.id)).toEqual(["d"]);
    expect(filterTasks(all, "all")).toHaveLength(5);
  });
});

describe("session actions (TDS §7.9)", () => {
  const noop = () => undefined;
  it("offers Stop only for a live owned process that supports it", () => {
    expect(
      sessionActions(session({ status: "running" }), noop, false).find((a) => a.label === "Stop")
        ?.supported,
    ).toBe(true);
    expect(sessionActions(session({ status: "completed" }), noop, false)).toHaveLength(0);
    const observed = sessionActions(
      session({ controlMode: "observe_only", origin: "observed" }),
      noop,
      false,
    );
    expect(observed.every((a) => !a.supported)).toBe(true);
    const noCapability = sessionActions(
      session({ capabilitiesSnapshot: { interrupt_managed_process: "unknown" } }),
      noop,
      false,
    );
    expect(noCapability.find((a) => a.label === "Stop")?.supported).toBe(false);
  });
});

describe("live updates", () => {
  it("invalidates the queries a runtime event affects, coalescing bursts", async () => {
    vi.useFakeTimers();
    try {
      const qc = client();
      const invalidated: unknown[] = [];
      qc.invalidateQueries = ((filters: { queryKey: unknown[] }) => {
        invalidated.push(filters.queryKey);
        return Promise.resolve();
      }) as typeof qc.invalidateQueries;
      const stop = subscribeLiveUpdates(qc, 50);
      await Promise.resolve();
      for (let i = 0; i < 20; i++) {
        ipc.emit("aaop://agent-event", { id: `e${i}`, sessionId: "s1" });
      }
      ipc.emit("aaop://task-updated", { schemaVersion: 1, task: { id: "t1" } });
      expect(invalidated).toHaveLength(0);
      vi.advanceTimersByTime(60);
      const keysSeen = invalidated.map((k) => JSON.stringify(k));
      expect(keysSeen).toContain(JSON.stringify(keys.sessionEvents("s1")));
      expect(keysSeen).toContain(JSON.stringify(keys.task("t1")));
      expect(keysSeen).toContain(JSON.stringify(["dashboard"]));
      // 20 events, one invalidation per key.
      expect(new Set(keysSeen).size).toBe(keysSeen.length);
      stop();
    } finally {
      vi.useRealTimers();
    }
  });
});
