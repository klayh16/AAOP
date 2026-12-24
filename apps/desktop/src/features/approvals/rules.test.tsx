import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApprovalCard } from "../../components/aaop/ApprovalCard";
import type { ApprovalListItem, ApprovalRule } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { ApprovalRulesCard } from "./ApprovalRulesCard";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));

function wrap(node: React.ReactNode) {
  return (
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      {node}
    </QueryClientProvider>
  );
}

const rule: ApprovalRule = {
  id: "r1",
  projectId: "p1",
  kind: "ask",
  pattern: "git push*",
  note: "never without me",
  createdAt: "2026-12-23T10:00:00.000Z",
};

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("approval rules", () => {
  it("lists rules, adds one, changes the mode and tries a command", async () => {
    ipc.respond = (command) => {
      switch (command) {
        case "approval_rules_list":
          return Promise.resolve([rule]);
        case "project_approval_auto":
          return Promise.resolve("off");
        case "approval_rule_test":
          return Promise.resolve({
            analysis: {
              description: null,
              actions: ["Pushes commits to a remote (git push)"],
              risks: [{ level: "high", text: "Matches your rule: git push*" }],
              level: "high",
            },
            matched: [{ id: "r1", kind: "ask", pattern: "git push*" }],
            autoAllow: null,
            whyNot: "it matches one of your always-ask rules",
          });
        default:
          return Promise.resolve(command === "approval_rule_add" ? rule : "low");
      }
    };
    render(wrap(<ApprovalRulesCard projectId="p1" />));
    const card = await screen.findByRole("region", { name: "Approval rules" });
    expect(await within(card).findByText("git push*")).toBeInTheDocument();
    expect(within(card).getByText("Always ask", { selector: "span" })).toHaveClass(
      "ao-chip-danger",
    );

    const note = within(card).getByRole("button", { name: "never without me" });
    expect(note).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(note);
    expect(note).toHaveAttribute("aria-expanded", "true");

    expect(await within(card).findByText("Every request waits for you.")).toBeInTheDocument();
    fireEvent.click(within(card).getByRole("tab", { name: "Low risk" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "project_set_approval_auto")?.args).toEqual({
        projectId: "p1",
        mode: "low",
      }),
    );

    fireEvent.change(within(card).getByLabelText("Kind"), { target: { value: "allow" } });
    fireEvent.change(within(card).getByPlaceholderText(/git push\*/), {
      target: { value: "npm run *" },
    });
    fireEvent.click(within(card).getByRole("button", { name: "Add rule" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "approval_rule_add")?.args).toEqual({
        projectId: "p1",
        kind: "allow",
        pattern: "npm run *",
        note: null,
      }),
    );

    fireEvent.change(within(card).getByLabelText("Try a command"), {
      target: { value: "git push origin main" },
    });
    fireEvent.click(within(card).getByRole("button", { name: "Check" }));
    const result = await within(card).findByLabelText("Result");
    expect(result).toHaveTextContent("Waits for you: it matches one of your always-ask rules");
    expect(result).toHaveTextContent("Matches your rule: git push*");
  });

  it("labels requests allowed automatically", () => {
    const auto = {
      id: "a1",
      taskId: null,
      sessionId: "s1",
      toolName: "Bash",
      scope: "once",
      requestId: "t1",
      operationType: "provider_tool_permission",
      operationPayload: { input: { command: "npm run typecheck" } },
      artifactFingerprint: null,
      evidenceRefs: [],
      riskLevel: "low",
      status: "approved",
      requestedAt: "2026-12-23T10:00:00.000Z",
      timeoutAt: null,
      decidedAt: "2026-12-23T10:00:00.000Z",
      decisionSource: "auto",
      decisionNote: "Allowed automatically: your rule npm run *.",
      taskTitle: null,
      sessionTitle: null,
      workingDirectory: null,
    } as unknown as ApprovalListItem;
    render(<ApprovalCard approval={auto} />);
    expect(screen.getByText("Allowed automatically")).toBeInTheDocument();
    expect(screen.getByText(/your rule npm run \*/)).toBeInTheDocument();
  });
});
