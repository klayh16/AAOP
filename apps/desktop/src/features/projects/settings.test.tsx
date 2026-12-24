import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useApp } from "../../app/store";
import type { Project } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { ProjectsPage } from "./ProjectsPage";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));

const project = {
  id: "p1",
  name: "app",
  rootPath: "/work/app",
  displayPath: "/work/app",
  isGit: true,
  gitRemoteUrl: null,
  defaultBranch: "main",
  createdAt: "",
  updatedAt: "",
  archivedAt: null,
} as unknown as Project;

function wrap(children: ReactNode) {
  return (
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      {children}
    </QueryClientProvider>
  );
}

beforeEach(() => {
  ipc.reset();
  ipc.respond = (command) =>
    Promise.resolve(
      command === "project_list" ? [project] : command === "project_approval_auto" ? "off" : [],
    );
});
afterEach(() => cleanup());

describe("project settings", () => {
  it("keeps the project page to everyday work and opens settings on their own screen", async () => {
    render(wrap(<ProjectsPage projectId="p1" />));
    fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
    expect(useApp.getState().route).toEqual({
      name: "projects",
      projectId: "p1",
      view: "settings",
    });
    expect(screen.queryByRole("region", { name: "Approval rules" })).toBeNull();
    expect(screen.queryByRole("region", { name: "Worktree setup" })).toBeNull();
    expect(screen.queryByRole("region", { name: "Verification presets" })).toBeNull();
  });

  it("holds the setup, verification, observation and approval cards, with a way back", async () => {
    render(wrap(<ProjectsPage projectId="p1" view="settings" />));
    expect(await screen.findByRole("region", { name: "Approval rules" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Worktree setup" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Verification presets" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Observe Claude Code" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "← app" }));
    expect(useApp.getState().route).toEqual({ name: "projects", projectId: "p1" });
  });
});
