import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApprovalCard } from "../../components/aaop/ApprovalCard";
import type { ApprovalListItem } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { SandboxCard } from "./SandboxCard";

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

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("sandboxed shell", () => {
  it("turns the sandbox on and saves edited lists", async () => {
    const stored = { enabled: false, domains: ["registry.npmjs.org"], writePaths: ["~/.npm"] };
    ipc.respond = (command, args) => {
      if (command === "project_sandbox") return Promise.resolve(stored);
      if (command === "project_set_sandbox")
        return Promise.resolve((args as { settings: typeof stored }).settings);
      return Promise.resolve([]);
    };
    render(wrap(<SandboxCard projectId="p1" />));
    const name = /Run Claude Code's shell in the sandbox/;
    await vi.waitFor(() => expect(screen.getByRole("checkbox", { name })).toBeEnabled());
    const toggle = screen.getByRole("checkbox", { name });
    expect(screen.getByLabelText("Hosts commands may reach")).toHaveValue("registry.npmjs.org");
    fireEvent.click(toggle);
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "project_set_sandbox")?.args).toEqual({
        projectId: "p1",
        settings: { enabled: true, domains: ["registry.npmjs.org"], writePaths: ["~/.npm"] },
      }),
    );
    const save = screen.getByRole("button", { name: "Save lists" });
    expect(save).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Hosts commands may reach"), {
      target: { value: "registry.npmjs.org\n\n *.expo.dev " },
    });
    fireEvent.click(save);
    await vi.waitFor(() =>
      expect(
        ipc.calls.filter((c) => c.command === "project_set_sandbox").at(-1)?.args,
      ).toMatchObject({ settings: { domains: ["registry.npmjs.org", "*.expo.dev"] } }),
    );
  });

  it("marks a request that asks to run outside the sandbox", () => {
    const approval = {
      id: "a1",
      taskId: null,
      sessionId: "s1",
      toolName: "Bash",
      scope: "once",
      requestId: "toolu_1",
      operationType: "provider_tool_permission",
      operationPayload: {
        tool_name: "Bash",
        input: { command: "npm ci", dangerouslyDisableSandbox: true },
      },
      artifactFingerprint: null,
      evidenceRefs: [],
      riskLevel: "medium",
      status: "pending",
      requestedAt: "2026-12-26T10:00:00.000Z",
      timeoutAt: new Date(Date.now() + 60_000).toISOString(),
      decidedAt: null,
      decisionSource: null,
      decisionNote: null,
      taskTitle: null,
      sessionTitle: "s",
      workingDirectory: "/repo",
    } as ApprovalListItem;
    const { rerender } = render(<ApprovalCard approval={approval} />);
    expect(screen.getByText("Asks to run outside the sandbox")).toBeInTheDocument();
    rerender(
      <ApprovalCard
        approval={{
          ...approval,
          operationPayload: { tool_name: "Bash", input: { command: "ls" } },
        }}
      />,
    );
    expect(screen.queryByText("Asks to run outside the sandbox")).toBeNull();
  });
});
