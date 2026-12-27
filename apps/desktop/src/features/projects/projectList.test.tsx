import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useApp } from "../../app/store";
import type { Project } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { ProjectsPage } from "./ProjectsPage";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));

const make = (id: string, extra: Partial<Project> = {}): Project => ({
  id,
  name: id,
  rootPath: `/work/${id}`,
  displayPath: `/work/${id}`,
  isGit: true,
  gitRemoteUrl: null,
  defaultBranch: "main",
  createdAt: "2026-12-01T00:00:00Z",
  updatedAt: "2026-12-01T00:00:00Z",
  archivedAt: null,
  pinnedAt: null,
  lastActivityAt: null,
  ...extra,
});

function wrap(children: ReactNode) {
  return (
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      {children}
    </QueryClientProvider>
  );
}

let projects: Project[] = [];
beforeEach(() => {
  ipc.reset();
  useApp.setState({ route: { name: "projects" }, history: [], lastBySection: {} });
  ipc.respond = (command, args) => {
    if (command === "project_list") return Promise.resolve(projects);
    if (command === "project_set_pinned") {
      const { projectId, pinned } = args as { projectId: string; pinned: boolean };
      const p = projects.find((x) => x.id === projectId);
      if (!p) return Promise.reject(new Error("unknown project"));
      return Promise.resolve({ ...p, pinnedAt: pinned ? "2026-12-27T00:00:00Z" : null });
    }
    if (command === "task_list")
      return Promise.resolve([
        { id: "t1", projectId: "alpha", status: "running" },
        { id: "t2", projectId: "alpha", status: "succeeded" },
      ]);
    return Promise.resolve([]);
  };
});
afterEach(() => cleanup());

describe("projects list", () => {
  it("shows last activity instead of a type column, and marks folders that are not Git", async () => {
    projects = [
      make("alpha", { lastActivityAt: new Date(Date.now() - 5 * 60_000).toISOString() }),
      make("plain-folder", { isGit: false }),
    ];
    render(wrap(<ProjectsPage projectId={undefined} />));
    await screen.findByText("alpha");
    const headers = screen.getAllByRole("columnheader").map((h) => h.textContent);
    expect(headers).toEqual(["Pinned", "Name", "Folder", "Last activity", "Tasks"]);
    const alpha = screen.getByText("alpha").closest("tr") as HTMLElement;
    expect(within(alpha).getByText("5m ago")).toBeInTheDocument();
    await within(alpha).findByText("· 1 active");
    const folder = screen.getByText("plain-folder").closest("tr") as HTMLElement;
    expect(within(folder).getByText("Not Git")).toBeInTheDocument();
    expect(within(folder).getByText("—")).toBeInTheDocument();
  });

  it("pins without opening the project, and stops at three", async () => {
    projects = [
      make("a", { pinnedAt: "2026-12-26T00:00:00Z" }),
      make("b", { pinnedAt: "2026-12-25T00:00:00Z" }),
      make("c"),
      make("d"),
    ];
    render(wrap(<ProjectsPage projectId={undefined} />));
    fireEvent.click(await screen.findByRole("button", { name: "Pin c to the top" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "project_set_pinned")?.args).toEqual({
        projectId: "c",
        pinned: true,
      }),
    );
    expect(useApp.getState().route).toEqual({ name: "projects" });
    expect(screen.getByRole("button", { name: "Unpin a" })).toHaveAttribute("aria-pressed", "true");

    cleanup();
    projects = [
      make("a", { pinnedAt: "2026-12-26T00:00:00Z" }),
      make("b", { pinnedAt: "2026-12-25T00:00:00Z" }),
      make("c", { pinnedAt: "2026-12-24T00:00:00Z" }),
      make("d"),
    ];
    render(wrap(<ProjectsPage projectId={undefined} />));
    const full = await screen.findByRole("button", { name: "You can pin up to 3 projects" });
    expect(full).toBeDisabled();
  });
});

describe("sections remember where you were", () => {
  it("comes back to the screen left in a section; from inside, goes to its list", () => {
    const { navigate, openSection } = useApp.getState();
    navigate({ name: "projects", projectId: "p1" });
    openSection("tasks");
    expect(useApp.getState().route).toEqual({ name: "tasks" });
    navigate({ name: "tasks", taskId: "t9", tab: "all" });
    openSection("projects");
    expect(useApp.getState().route).toEqual({ name: "projects", projectId: "p1" });
    openSection("tasks");
    expect(useApp.getState().route).toEqual({ name: "tasks", taskId: "t9", tab: "all" });
    // Clicking the open section again leaves the detail.
    openSection("tasks");
    expect(useApp.getState().route).toEqual({ name: "tasks" });
  });

  it("does not come back to the New task form", () => {
    const { navigate, openSection } = useApp.getState();
    navigate({ name: "tasks", taskId: "t1" });
    navigate({ name: "task-new" });
    openSection("projects");
    openSection("tasks");
    expect(useApp.getState().route).toEqual({ name: "tasks", taskId: "t1" });
  });
});
