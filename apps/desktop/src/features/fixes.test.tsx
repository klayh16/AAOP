import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SessionRow } from "../components/aaop/Rows";
import type { DashboardSummary, ProviderInstallation } from "../lib/api";
import { session, task } from "../test/fixtures";
import { ipc } from "../test/tauri-mock";
import { OverviewPage } from "./overview/OverviewPage";
import { StallSetting } from "./tasks/TaskDetail";

vi.mock("@tauri-apps/api/core", async () => import("../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../test/tauri-mock"));

function wrap(children: ReactNode) {
  return (
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      {children}
    </QueryClientProvider>
  );
}

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("compact session rows", () => {
  it("keep the title in a narrow panel", () => {
    render(
      <SessionRow compact session={session({ title: "Write alpha" })} onOpen={() => undefined} />,
    );
    expect(screen.getByText("Write alpha")).toBeInTheDocument();
    expect(screen.queryByText("Claude Code")).toBeNull();
    expect(screen.getByText("Managed")).toBeInTheDocument();
  });
});

describe("needs attention", () => {
  it("counts the rows it shows: a task's own session is not counted twice", async () => {
    const failedTask = task({ id: "t-failed", status: "failed", title: "Broken task" });
    const summary: DashboardSummary = {
      sessionsByStatus: {},
      tasksByStatus: {},
      activeSessions: [],
      attentionSessions: [
        session({ id: "s1", status: "unknown", taskId: "t-failed", title: "Of the task" }),
        session({ id: "s2", status: "failed", taskId: null, title: "Loose session" }),
      ],
      activeTasks: [failedTask],
      recentEvents: [],
      providers: [
        {
          id: "i1",
          provider: "claude_code",
          executablePath: "/usr/local/bin/claude",
          version: "2.1.354",
          availability: "available",
          capabilities: {
            version: "2.1.354",
            availability: "available",
            flags: {},
            capabilities: {},
            problem: null,
          },
          lastProbedAt: null,
          createdAt: "",
          updatedAt: "",
        } as unknown as ProviderInstallation,
      ],
      projectCount: 1,
      pendingApprovals: [],
    };
    ipc.respond = () => Promise.resolve(summary);
    render(wrap(<OverviewPage />));
    const list = await screen
      .findByRole("listbox", { name: "Needs attention" })
      .catch(() => screen.findByLabelText("Needs attention"));
    expect(within(list).getByText("Broken task")).toBeInTheDocument();
    expect(within(list).getByText("Loose session")).toBeInTheDocument();
    expect(within(list).queryByText("Of the task")).toBeNull();
    const head = screen.getByText("Needs attention", { selector: "h2, h3, span" }).parentElement;
    expect(head?.textContent).toContain("2");
  });
});

describe("stall threshold", () => {
  it("is set in minutes and sent in seconds", async () => {
    ipc.respond = () => Promise.resolve(task({ stallAfterSeconds: 900 }));
    render(wrap(<StallSetting task={task()} />));
    const input = screen.getByLabelText("Suggest a stall after");
    expect(input).toHaveValue("10");
    fireEvent.change(input, { target: { value: "0" } });
    expect(screen.getByText("Between 1 and 1440 minutes.")).toBeInTheDocument();
    fireEvent.change(input, { target: { value: "15" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "task_set_stall_after")?.args).toEqual({
        taskId: task().id,
        seconds: 900,
      }),
    );
  });
});
