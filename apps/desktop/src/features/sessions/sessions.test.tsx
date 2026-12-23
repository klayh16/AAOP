import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { sessionSubtitle } from "../../components/aaop/Rows";
import type { AgentEvent } from "../../lib/api";
import { session } from "../../test/fixtures";
import { ipc } from "../../test/tauri-mock";
import { describeSessionReason, SessionDetail, TIMELINE_PAGE } from "./SessionDetail";
import { SessionsPage, turnsByTask } from "./SessionsPage";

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

function event(n: number): AgentEvent {
  return {
    id: `e${n}`,
    sessionId: "s",
    taskId: null,
    provider: "claude_code",
    providerEventId: null,
    eventType: "assistant.message",
    source: "stdout",
    occurredAt: `2026-12-23T10:${String(Math.floor(n / 60)).padStart(2, "0")}:${String(n % 60).padStart(2, "0")}.000Z`,
    receivedAt: "2026-12-23T10:00:00.000Z",
    sequenceNo: n,
    summary: `event ${n}`,
    payload: {},
    rawPayloadRef: null,
  } as unknown as AgentEvent;
}

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("agent sessions", () => {
  it("never repeats the title as the subtitle, and numbers a task's turns", () => {
    const a = session({
      id: "a",
      title: "Fix login",
      taskId: "t1",
      taskTitle: "Fix login",
      projectName: "web",
      createdAt: "2026-12-23T10:00:00Z",
    });
    const b = session({
      id: "b",
      title: "Fix login",
      taskId: "t1",
      taskTitle: "Fix login",
      projectName: "web",
      createdAt: "2026-12-23T11:00:00Z",
    });
    const turns = turnsByTask([b, a]);
    expect(turns.get("a")).toBe(1);
    expect(turns.get("b")).toBe(2);
    expect(sessionSubtitle(b, turns.get("b"))).toBe("web · Turn 2");
    const review = session({
      title: "Review: Database",
      taskId: null,
      taskTitle: null,
      projectName: "app",
    });
    expect(sessionSubtitle(review)).toBe("app · no task");
  });

  it("explains a normal end in plain words", () => {
    expect(describeSessionReason("completed", "provider reported success")).toContain(
      "ended normally",
    );
    expect(describeSessionReason("failed", "exit 3")).toBe("exit 3");
  });

  it("filters the list by project", async () => {
    ipc.respond = (command) => {
      if (command === "session_list")
        return Promise.resolve([
          session({ id: "a", title: "In web", projectId: "p1", projectName: "web" }),
          session({ id: "b", title: "In app", projectId: "p2", projectName: "app" }),
        ]);
      if (command === "project_list")
        return Promise.resolve([
          { id: "p1", name: "web" },
          { id: "p2", name: "app" },
        ]);
      return Promise.resolve([]);
    };
    render(wrap(<SessionsPage sessionId={undefined} tab="all" />));
    expect(await screen.findByText("In web")).toBeInTheDocument();
    expect(screen.getByText("In app")).toBeInTheDocument();
    await screen.findByRole("option", { name: "app" });
    fireEvent.change(screen.getByLabelText("Project"), { target: { value: "p2" } });
    expect(screen.queryByText("In web")).toBeNull();
    expect(screen.getByText("In app")).toBeInTheDocument();
  });

  it("shows the full title, Stop beside it, and the newest events first by page", async () => {
    const long = "Review: " + "a very long step title ".repeat(10);
    ipc.respond = (command, args) => {
      if (command === "session_get")
        return Promise.resolve(
          session({ title: long, status: "running", taskId: null, taskTitle: null }),
        );
      if (command === "session_events_page") {
        const { offset, filter } = args as { offset: number; filter: string };
        if (filter === "hooks") return Promise.resolve({ events: [], total: 0 });
        const all = Array.from({ length: 120 }, (_, i) => event(120 - i));
        return Promise.resolve({ events: all.slice(offset, offset + TIMELINE_PAGE), total: 120 });
      }
      return Promise.resolve([]);
    };
    render(wrap(<SessionDetail sessionId="s" />));
    const title = await screen.findByRole("heading", { level: 1 });
    expect(title).toHaveTextContent(long.trim());
    const header = title.parentElement as HTMLElement;
    expect(within(header).getByRole("button", { name: "Stop" })).toBeInTheDocument();
    expect(screen.queryByText(/Send instruction unavailable/)).toBeNull();
    expect(await screen.findByText("event 120")).toBeInTheDocument();
    expect(screen.queryByText("event 70")).toBeNull();
    expect(screen.getAllByText("1–50 of 120").length).toBe(2);
    fireEvent.click(screen.getAllByRole("button", { name: /Older/ })[0] as HTMLElement);
    expect(await screen.findByText("event 70")).toBeInTheDocument();
    await vi.waitFor(() =>
      expect(
        ipc.calls.some(
          (c) =>
            c.command === "session_events_page" && (c.args as { offset: number }).offset === 50,
        ),
      ).toBe(true),
    );
  });
});
