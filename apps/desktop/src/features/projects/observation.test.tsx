import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { IntegrationPreview, IntegrationStatus, Project } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { ObservationCard } from "./ObservationCard";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));

const project: Project = {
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
} as Project;

const status = (
  state: IntegrationStatus["state"],
  problem: string | null = null,
): IntegrationStatus => ({
  state,
  settingsPath: "/work/app/.claude/settings.local.json",
  problem,
  gitIgnored: false,
});

const preview: IntegrationPreview = {
  action: "install",
  settingsPath: "/work/app/.claude/settings.local.json",
  before: '{\n  "model": "opus"\n}\n',
  after: '{\n  "model": "opus",\n  "hooks": {}\n}\n',
  beforeHash: "h1",
  excludePath: "/work/app/.git/info/exclude",
  excludeLine: ".claude/settings.local.json",
  changes: true,
};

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

describe("observation card", () => {
  it("shows the exact change before installing and sends the previewed hash", async () => {
    ipc.respond = (command) =>
      Promise.resolve(
        command === "observation_status"
          ? status("not_installed")
          : command === "observation_preview"
            ? preview
            : status("installed"),
      );
    render(wrap(<ObservationCard project={project} />));
    expect(await screen.findByText(/cannot stop, resume or control/)).toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "Install…" }));
    const line = (text: string) => (_: string, el: Element | null) =>
      el?.tagName === "DIV" && el.textContent === text;
    expect(await screen.findByText(line('+   "hooks": {}'))).toHaveClass("ao-diff-add");
    expect(screen.getByText(line('-   "model": "opus"'))).toHaveClass("ao-diff-del");
    expect(screen.getByText(line("+ .claude/settings.local.json"))).toHaveClass("ao-diff-add");
    fireEvent.click(screen.getByRole("button", { name: "Install hooks" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "observation_apply")?.args).toEqual({
        projectId: "p1",
        action: "install",
        beforeHash: "h1",
      }),
    );
  });

  it("offers no change when the settings file is invalid", async () => {
    ipc.respond = () => Promise.resolve(status("settings_invalid", "the file is not valid JSON"));
    render(wrap(<ObservationCard project={project} />));
    expect(await screen.findByText("the file is not valid JSON")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Install|Repair|Uninstall/ })).toBeNull();
  });

  it("offers repair and uninstall for stale entries", async () => {
    ipc.respond = () => Promise.resolve(status("needs_repair"));
    render(wrap(<ObservationCard project={project} />));
    expect(await screen.findByRole("button", { name: "Repair…" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Uninstall…" })).toBeInTheDocument();
  });
});
