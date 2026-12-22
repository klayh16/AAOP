import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SessionRow } from "../components/aaop/Rows";
import type { ProviderInstallation } from "../lib/api";
import { session, task } from "../test/fixtures";
import { ipc } from "../test/tauri-mock";
import { SettingsPage } from "./settings/SettingsPage";
import { NewTaskPage } from "./tasks/NewTaskPage";

vi.mock("@tauri-apps/api/core", async () => import("../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../test/tauri-mock"));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

function install(
  provider: ProviderInstallation["provider"],
  version: string,
  approvals = false,
): ProviderInstallation {
  return {
    id: `i-${provider}`,
    provider,
    executablePath: `/usr/local/bin/${provider}`,
    version,
    availability: "available",
    capabilities: {
      version,
      availability: "available",
      flags: {},
      capabilities: { approval_events: approvals ? "supported" : "unsupported" } as never,
      problem: null,
    },
    lastProbedAt: null,
    createdAt: "",
    updatedAt: "",
  };
}

const installs = [
  install("claude_code", "2.1.354", true),
  install("codex", "0.179.0"),
  install("gemini_cli", "0.74.1"),
];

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

describe("choosing the agent for a task", () => {
  it("offers each available CLI, labels the unverified ones and sends the choice", async () => {
    ipc.respond = (command) => {
      if (command === "provider_list_installations") return Promise.resolve(installs);
      if (command === "project_list")
        return Promise.resolve([
          {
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
          },
        ]);
      if (command === "project_get_worktree_setup")
        return Promise.resolve({ copyFiles: [], setupCommands: [] });
      if (command === "task_create") return Promise.resolve(task({ provider: "codex" }));
      return Promise.resolve([]);
    };
    render(wrap(<NewTaskPage projectId={undefined} />));
    const agent = await screen.findByLabelText("Agent");
    await vi.waitFor(() =>
      expect(screen.getAllByRole("option").map((o) => o.textContent)).toContain(
        "Codex 0.179.0 (experimental)",
      ),
    );
    expect(screen.getByRole("option", { name: /Claude Code 2.1.354$/ })).toBeInTheDocument();
    // Claude offers the approval bridge.
    expect(screen.getByRole("option", { name: /Ask me/ })).toBeInTheDocument();

    fireEvent.change(agent, { target: { value: "codex" } });
    expect(
      screen.getByText(/has not yet been checked with a real, signed-in run/),
    ).toBeInTheDocument();
    expect(screen.queryByRole("option", { name: /Ask me/ })).toBeNull();
    expect(screen.getByRole("option", { name: /Workspace sandbox/ })).toBeInTheDocument();
    expect(screen.queryByText("Always allowed")).toBeNull();

    fireEvent.change(screen.getByLabelText(/^Title/), { target: { value: "Try Codex" } });
    fireEvent.change(screen.getByLabelText(/^Objective/), { target: { value: "Do it" } });
    fireEvent.click(screen.getByRole("button", { name: /^Save/ }));
    await vi.waitFor(() => {
      const input = (
        ipc.calls.find((c) => c.command === "task_create")?.args as {
          input: Record<string, unknown>;
        }
      ).input;
      expect(input.provider).toBe("codex");
      expect((input.permissionPolicy as { mode: string }).mode).toBe("dontAsk");
    });
  });
});

describe("settings", () => {
  it("lists every provider with its own detect action", async () => {
    ipc.respond = (command) =>
      Promise.resolve(
        command === "provider_list_installations"
          ? [installs[1]]
          : { received: 0, rateLimited: 0, outsideProjects: 0, rejected: 0, invalid: 0 },
      );
    render(wrap(<SettingsPage />));
    expect(await screen.findByText("Claude Code not found")).toBeInTheDocument();
    expect(screen.getByText("Gemini CLI not found")).toBeInTheDocument();
    expect(screen.getAllByText("Experimental")).toHaveLength(2);
    fireEvent.click(screen.getAllByRole("button", { name: "Detect again" })[1] as HTMLElement);
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "provider_detect_installations")?.args).toEqual({
        path: null,
        provider: "codex",
      }),
    );
  });
});

describe("session rows", () => {
  it("name the session's own provider", () => {
    render(<SessionRow session={session({ provider: "gemini_cli" })} onOpen={() => undefined} />);
    expect(screen.getByText("Gemini CLI")).toBeInTheDocument();
  });
});

describe("prompt preview", () => {
  it("shows the exact prompt the backend composes from the form", async () => {
    ipc.respond = (command) => {
      if (command === "provider_list_installations") return Promise.resolve(installs);
      if (command === "project_list")
        return Promise.resolve([
          {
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
          },
        ]);
      if (command === "project_get_worktree_setup")
        return Promise.resolve({ copyFiles: [], setupCommands: [] });
      if (command === "task_preview_prompt")
        return Promise.resolve("Task: Contact\n\nObjective:\nAdd it.\n");
      return Promise.resolve([]);
    };
    render(wrap(<NewTaskPage projectId={undefined} />));
    expect(await screen.findByText(/the agent plans the steps itself/)).toBeInTheDocument();
    const preview = screen.getByRole("button", { name: "Preview prompt" });
    expect(preview).toBeDisabled();
    fireEvent.change(screen.getByLabelText(/^Title/), { target: { value: "Contact" } });
    fireEvent.change(screen.getByLabelText(/^Objective/), { target: { value: "Add it." } });
    fireEvent.click(preview);
    expect(await screen.findByText("Prompt the agent receives")).toBeInTheDocument();
    expect(await screen.findByText(/Objective:\s*Add it\./)).toBeInTheDocument();
    const sent = ipc.calls.find((c) => c.command === "task_preview_prompt")?.args as {
      contract: { title: string; objective: string };
    };
    expect(sent.contract).toMatchObject({ title: "Contact", objective: "Add it." });
  });
});
