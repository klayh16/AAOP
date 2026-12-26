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
  it("groups rules, adds one to a group, changes the mode and explains each part", async () => {
    const allow: ApprovalRule = { ...rule, id: "r2", kind: "allow", pattern: "npm ci", note: null };
    ipc.respond = (command) => {
      switch (command) {
        case "approval_rules_list":
          return Promise.resolve([allow, rule]);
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
            parts: [
              { text: "npm ci", outcome: "allowed_by_rule", rule: "npm ci", risk: null },
              { text: "npm run typecheck", outcome: "builtin_safe", rule: null, risk: null },
              { text: "git push origin main", outcome: "asked", rule: "git push*", risk: null },
            ],
          });
        default:
          return Promise.resolve(command === "approval_rule_add" ? rule : "low");
      }
    };
    render(wrap(<ApprovalRulesCard projectId="p1" />));
    const card = await screen.findByRole("region", { name: "Approval rules" });
    const ask = within(card).getByRole("region", { name: "Always ask rules" });
    const allowGroup = within(card).getByRole("region", { name: "Allow rules" });
    expect(await within(ask).findByText("git push*")).toBeInTheDocument();
    expect(within(allowGroup).getByText("npm ci")).toBeInTheDocument();
    expect(within(ask).queryByText("npm ci")).toBeNull();

    const note = within(ask).getByRole("button", { name: "never without me" });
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

    // A pattern matching everything cannot be added.
    const allowPattern = within(allowGroup).getByLabelText("Pattern");
    fireEvent.change(allowPattern, { target: { value: "*" } });
    expect(within(allowGroup).getByRole("alert")).toHaveTextContent(/every command/);
    expect(within(allowGroup).getByRole("button", { name: "Add" })).toBeDisabled();

    fireEvent.change(allowPattern, { target: { value: "npm run *" } });
    fireEvent.click(within(allowGroup).getByRole("button", { name: "Add" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "approval_rule_add")?.args).toEqual({
        projectId: "p1",
        kind: "allow",
        pattern: "npm run *",
        note: null,
      }),
    );

    fireEvent.change(within(card).getByLabelText("Try a command"), {
      target: { value: "npm ci && npm run typecheck && git push origin main" },
    });
    fireEvent.click(within(card).getByRole("button", { name: "Check" }));
    const result = await within(card).findByLabelText("Result");
    expect(result).toHaveTextContent("Waits for you: it matches one of your always-ask rules");
    const parts = within(result).getAllByRole("listitem");
    expect(parts[0]).toHaveTextContent("npm ciAllow: npm ci");
    expect(parts[1]).toHaveTextContent("Safe built-in");
    expect(parts[2]).toHaveTextContent("Always ask: git push*");

    // Typing a pattern previews which parts of the tried command it matches.
    fireEvent.change(allowPattern, { target: { value: "npm run *" } });
    expect(within(allowGroup).getByText(/Matches in the command below/)).toHaveTextContent(
      "npm run typecheck",
    );
    fireEvent.change(allowPattern, { target: { value: "cargo *" } });
    expect(within(allowGroup).getByText("Matches no part of the command below.")).toBeVisible();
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

  it("turns agent guidance off for the project", async () => {
    ipc.respond = (command) => {
      if (command === "project_agent_guidance") return Promise.resolve(true);
      if (command === "project_set_agent_guidance") return Promise.resolve(false);
      if (command === "project_approval_auto") return Promise.resolve("low");
      return Promise.resolve([]);
    };
    render(wrap(<ApprovalRulesCard projectId="p1" />));
    const box = await screen.findByRole("checkbox", {
      name: /Guide agents toward commands AAOP can check/,
    });
    await vi.waitFor(() => expect(box).toBeChecked());
    fireEvent.click(box);
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "project_set_agent_guidance")?.args).toEqual({
        projectId: "p1",
        on: false,
      }),
    );
  });

  it("suggests patterns approved by hand and labels unused and dead rules", async () => {
    const allow: ApprovalRule = { ...rule, id: "r2", kind: "allow", pattern: "npm ci", note: null };
    const dead: ApprovalRule = {
      ...rule,
      id: "r3",
      kind: "allow",
      pattern: "rm -rf /tmp/*",
      note: null,
    };
    ipc.respond = (command) => {
      switch (command) {
        case "approval_rules_list":
          return Promise.resolve([allow, dead]);
        case "project_approval_auto":
          return Promise.resolve("low");
        case "project_agent_guidance":
          return Promise.resolve(true);
        case "approval_rule_insights":
          return Promise.resolve({
            days: 14,
            suggestions: [{ pattern: "npx expo", count: 8, lastAt: "2026-12-24T10:00:00.000Z" }],
            usage: [
              { ruleId: "r2", count: 34 },
              { ruleId: "r3", count: 0 },
            ],
            neverApplies: [
              { ruleId: "r3", reason: "Never applies: high risk", detail: "It is high risk." },
            ],
          });
        case "approval_rule_add":
          return Promise.resolve({ ...allow, id: "r4", pattern: "npx expo" });
        default:
          return Promise.resolve([]);
      }
    };
    render(wrap(<ApprovalRulesCard projectId="p1" />));
    const box = await screen.findByLabelText("Suggested from your approvals");
    expect(box).toHaveTextContent("npx expo");
    expect(box).toHaveTextContent("approved by you 8×");
    const allowRules = screen.getByRole("region", { name: "Allow rules" });
    expect(within(allowRules).getByText("used 34× in 14 days")).toBeInTheDocument();
    expect(within(allowRules).getByText("Never applies: high risk")).toBeInTheDocument();
    fireEvent.click(within(box).getByRole("button", { name: "Add…" }));
    fireEvent.click(await screen.findByRole("button", { name: "Add rule" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "approval_rule_add")?.args).toEqual({
        projectId: "p1",
        kind: "allow",
        pattern: "npx expo",
        note: null,
      }),
    );
  });
});
