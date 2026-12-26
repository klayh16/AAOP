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
  it("folds long input, shows all of it on request, and the time left", () => {
    const wide = "x".repeat(5000);
    render(
      <ApprovalCard approval={approval({ operationPayload: { input: { command: wide } } })} />,
    );
    expect(screen.queryByText(wide)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show all 5000 characters" }));
    expect(screen.getByText(wide)).toBeInTheDocument();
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

describe("approval summary", () => {
  it("folds input by lines", () => {
    const long = Array.from({ length: 30 }, (_, i) => `echo line-${i}`).join("\n");
    render(
      <ApprovalCard approval={approval({ operationPayload: { input: { command: long } } })} />,
    );
    expect(screen.getByText(/echo line-5/)).toBeInTheDocument();
    expect(screen.queryByText(/echo line-29/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show all 30 lines" }));
    expect(screen.getByText(/echo line-29/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Show less" }));
    expect(screen.queryByText(/echo line-29/)).toBeNull();
    cleanup();
    render(<ApprovalCard approval={approval()} />);
    expect(screen.getByText(/git push origin aaop\/fix-login/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Show all/ })).toBeNull();
  });

  it("says what the call does and where the risk is, with high risk in red", () => {
    render(
      <ApprovalCard
        approval={approval({
          analysis: {
            description: "Push the fix",
            actions: ["Pushes commits to a remote (git push)"],
            risks: [{ level: "high", text: "Publishes commits to a remote (git push)" }],
            level: "high",
          },
        })}
      />,
    );
    const summary = screen.getByLabelText("Summary");
    expect(summary).toHaveTextContent("The agent says: Push the fix");
    expect(summary).toHaveTextContent("Pushes commits to a remote (git push)");
    expect(summary).toHaveTextContent("Publishes commits to a remote");
    expect(screen.getByText("high risk")).toHaveClass("ao-chip-danger");
    expect(screen.getByRole("button", { name: /^Deny/ })).toBeInTheDocument();
  });

  it("uses AAOP's reading of the risk over the stored level, and says when it only reads", () => {
    render(
      <ApprovalCard
        approval={approval({
          riskLevel: "high",
          analysis: { description: null, actions: [], risks: [], level: "low" },
        })}
      />,
    );
    expect(screen.queryByText("high risk")).toBeNull();
    expect(screen.getByLabelText("Summary")).toHaveTextContent("Reads only");
  });

  it("does not call a call that writes inside the project read-only", () => {
    render(
      <ApprovalCard
        approval={approval({
          analysis: {
            description: null,
            actions: ["Writes 13 files: a.ts, b.ts, c.ts and 10 more", "Runs npm run lint"],
            risks: [],
            level: "low",
          },
        })}
      />,
    );
    const summary = screen.getByLabelText("Summary");
    expect(summary).not.toHaveTextContent("Reads only");
    expect(summary).toHaveTextContent("Nothing risky found");
    expect(summary).toHaveTextContent("inside the project or temporary folders");
    expect(summary).toHaveTextContent("Writes 13 files");
  });

  it("says when a call only cleans up temporary files", () => {
    render(
      <ApprovalCard
        approval={approval({
          analysis: {
            description: null,
            actions: ["Cleans up /tmp/ham-clean.cYbB2S, /tmp/ham-nav.log"],
            risks: [],
            level: "low",
          },
        })}
      />,
    );
    expect(screen.getByLabelText("Summary")).toHaveTextContent(
      "Nothing risky found: it only cleans up temporary files.",
    );
  });
});

describe("approvals page", () => {
  it("pages the decided requests", async () => {
    ipc.respond = (command, args) => {
      if (command === "approval_list") return Promise.resolve([]);
      if (command === "approval_page") {
        const { offset } = args as { offset: number };
        const items = Array.from({ length: 20 }, (_, i) =>
          approval({ id: `d${offset + i}`, status: "approved", decisionSource: "user" }),
        );
        return Promise.resolve({ items, total: 45 });
      }
      return Promise.resolve(null);
    };
    render(
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <ApprovalsPage />
      </QueryClientProvider>,
    );
    fireEvent.click(await screen.findByRole("tab", { name: "All" }));
    expect((await screen.findAllByText("1–20 of 45")).length).toBe(2);
    fireEvent.click(screen.getAllByRole("button", { name: "Older ›" })[0] as HTMLElement);
    await vi.waitFor(() =>
      expect(
        ipc.calls
          .filter((c) => c.command === "approval_page")
          .map((c) => (c.args as { offset: number }).offset),
      ).toContain(20),
    );
    expect((await screen.findAllByText("21–40 of 45")).length).toBe(2);
  });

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
    fireEvent.click(await screen.findByRole("button", { name: /^Deny/ }));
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
