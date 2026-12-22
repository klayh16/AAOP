import { cleanup, render, screen } from "@testing-library/react";
import { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { ipc } from "./test/tauri-mock";

vi.mock("@tauri-apps/api/core", async () => import("./test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("./test/tauri-mock"));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: () => Promise.resolve(null) }));

const status = { schemaVersion: 1, appVersion: "0.1.0", milestone: "M3", databaseSchemaVersion: 2 };
const dashboard = {
  sessionsByStatus: {},
  tasksByStatus: {},
  activeSessions: [],
  attentionSessions: [],
  activeTasks: [],
  recentEvents: [],
  providers: [
    {
      id: "i1",
      provider: "claude_code",
      executablePath: "/x/claude",
      version: "2.1.353",
      availability: "available",
      capabilities: { problem: null },
    },
  ],
  projectCount: 1,
  pendingApprovals: [] as unknown[],
};

function client() {
  return new QueryClient({ defaultOptions: { queries: { retry: false, refetchInterval: false } } });
}

describe("App", () => {
  beforeEach(() => ipc.reset());
  afterEach(() => cleanup());

  it("opens on the overview with the implemented sections", async () => {
    ipc.respond = (command) => {
      if (command === "app_get_runtime_status") return Promise.resolve(status);
      if (command === "dashboard_get_summary") return Promise.resolve(dashboard);
      return Promise.resolve([]);
    };
    render(<App client={client()} />);
    expect(screen.getByRole("status")).toHaveTextContent("Connecting");
    expect(await screen.findByRole("heading", { name: "Overview" })).toBeInTheDocument();
    const nav = screen.getByRole("navigation", { name: "Primary" });
    const labels = Array.from(nav.querySelectorAll(".ao-nav-item")).map((b) => b.textContent);
    expect(labels).toEqual([
      "Overview",
      "Approvals",
      "Tasks",
      "Plans",
      "Agent sessions",
      "Activity",
      "Projects",
      "Settings",
      "⌘KSearch and commands",
    ]);
    expect(nav).not.toHaveTextContent("Verification");
    expect(await screen.findByText("No session is running")).toBeInTheDocument();
  });

  it("guides the first run when no project exists", async () => {
    ipc.respond = (command) => {
      if (command === "app_get_runtime_status") return Promise.resolve(status);
      if (command === "dashboard_get_summary")
        return Promise.resolve({ ...dashboard, projectCount: 0 });
      return Promise.resolve([]);
    };
    render(<App client={client()} />);
    expect(await screen.findByRole("heading", { name: "Set up AAOP" })).toBeInTheDocument();
    expect(screen.getByText("No projects yet")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Create task/ })).toBeDisabled();
  });

  it("shows an error state when the runtime call fails", async () => {
    ipc.respond = () => Promise.reject({ code: "internal", message: "boom", retryable: false });
    render(<App client={client()} />);
    expect(await screen.findByRole("alert", {}, { timeout: 5000 })).toHaveTextContent("boom");
  });
});
