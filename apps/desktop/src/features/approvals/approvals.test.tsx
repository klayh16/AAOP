import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  ApprovalCard,
  approvalInput,
  outcome,
  remaining,
} from "../../components/aaop/ApprovalCard";
import type { ApprovalListItem } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { ApprovalsPage, sortDecided } from "./ApprovalsPage";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));

function approval(overrides: Partial<ApprovalListItem> = {}): ApprovalListItem {
  return {
    id: "a1",
    taskId: "t1",
    sessionId: "01a29840-0000-7000-8000-00000000b001",
    toolName: "Bash",
    scope: "once",
    requestId: "toolu_1",
    operationType: "provider_tool_permission",
    operationPayload: {
      tool_name: "Bash",
      input: { command: "git push origin aaop/fix-login", description: "Push" },
    },
    artifactFingerprint: null,
    evidenceRefs: [],
    riskLevel: "high",
    status: "pending",
    requestedAt: "2026-12-21T10:00:00.000Z",
    timeoutAt: new Date(Date.now() + 8 * 60_000 + 42_000).toISOString(),
    decidedAt: null,
    decisionSource: null,
    decisionNote: null,
    taskTitle: "Fix login redirect loop",
    sessionTitle: "Fix login redirect loop",
    workingDirectory:
      "/Users/me/Library/Application Support/dev.aaop.desktop/worktrees/x/fix-login",
    ...overrides,
  };
}

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("approval card", () => {
  it("shows the exact tool input, never truncated, and the time left", () => {
    const long = "x".repeat(5000);
    render(
      <ApprovalCard approval={approval({ operationPayload: { input: { command: long } } })} />,
    );
    expect(screen.getByText(long)).toBeInTheDocument();
    expect(screen.getByText(/\d:\d\d left/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Allow once/ })).toBeInTheDocument();
  });

  it("labels every outcome, and nobody-answered denials as such", () => {
    expect(outcome(approval({ status: "approved", scope: "session" })).label).toBe(
      "Allowed for this session",
    );
    expect(outcome(approval({ status: "approved", decisionSource: "policy" })).label).toBe(
      "Allowed · session rule",
    );
    expect(outcome(approval({ status: "expired", decisionSource: "timeout" })).label).toBe(
      "Denied · timed out",
    );
    expect(outcome(approval({ status: "rejected", decisionSource: "app_unavailable" })).label).toBe(
      "Denied · AAOP was closed",
    );
    expect(
      outcome(approval({ status: "rejected", decisionSource: "user", decisionNote: "No." })).note,
    ).toBe("Message to the agent: No.");
  });

  it("formats commands and other inputs", () => {
    expect(approvalInput(approval())).toContain("git push origin aaop/fix-login");
    expect(
      approvalInput(approval({ operationPayload: { input: { file_path: "a.ts" } } })),
    ).toContain('"file_path"');
    expect(remaining("2026-12-21T10:08:42.000Z", Date.parse("2026-12-21T10:00:00.000Z"))).toBe(
      "8:42",
    );
    expect(remaining("2026-12-21T09:00:00.000Z", Date.parse("2026-12-21T10:00:00.000Z"))).toBe(
      "0:00",
    );
  });

  it("lists denials nobody answered first", () => {
    const sorted = sortDecided([
      approval({
        id: "user",
        status: "approved",
        decisionSource: "user",
        requestedAt: "2026-12-21T10:05:00.000Z",
      }),
      approval({
        id: "timeout",
        status: "expired",
        decisionSource: "timeout",
        requestedAt: "2026-12-21T10:00:00.000Z",
      }),
    ]);
    expect(sorted.map((a) => a.id)).toEqual(["timeout", "user"]);
  });
});

describe("approvals page", () => {
  it("allows with A and allows for the session with Shift+A", async () => {
    ipc.respond = (command, args) => {
      if (command === "approval_list") {
        const filters = (args as { filters: { statuses?: string[] } }).filters;
        return Promise.resolve(filters.statuses?.includes("pending") ? [approval()] : []);
      }
      return Promise.resolve(approval({ status: "approved" }));
    };
    render(
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <ApprovalsPage />
      </QueryClientProvider>,
    );
    expect(
      await screen.findByRole("article", { name: "Permission request: Bash" }),
    ).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "a" });
    fireEvent.keyDown(window, { key: "A", shiftKey: true });
    await vi.waitFor(() => {
      const decisions = ipc.calls.filter((c) => c.command === "approval_decide").map((c) => c.args);
      expect(decisions).toEqual([
        { approvalId: "a1", choice: "allow", scope: "once", message: null },
        { approvalId: "a1", choice: "allow", scope: "session", message: null },
      ]);
    });
  });

  it("denies with a message from the dialog", async () => {
    ipc.respond = (command, args) => {
      if (command === "approval_list") {
        const filters = (args as { filters: { statuses?: string[] } }).filters;
        return Promise.resolve(filters.statuses?.includes("pending") ? [approval()] : []);
      }
      return Promise.resolve(approval({ status: "rejected" }));
    };
    render(
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <ApprovalsPage />
      </QueryClientProvider>,
    );
    fireEvent.click(await screen.findByRole("button", { name: /Deny…/ }));
    fireEvent.change(await screen.findByLabelText("Message to the agent (optional)"), {
      target: { value: "Do not push." },
    });
    fireEvent.click(screen.getByRole("button", { name: /^Deny/ }));
    await vi.waitFor(() => {
      expect(ipc.calls.find((c) => c.command === "approval_decide")?.args).toEqual({
        approvalId: "a1",
        choice: "deny",
        scope: "once",
        message: "Do not push.",
      });
    });
  });
});
