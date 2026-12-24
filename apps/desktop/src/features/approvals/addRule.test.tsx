import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApprovalCard } from "../../components/aaop/ApprovalCard";
import type {
  ApprovalListItem,
  AutoMode,
  PartVerdict,
  RuleCandidate,
  RulePreview,
} from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { AddRuleDialog, canPick, pickedAtFirst } from "./AddRuleDialog";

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

const approval: ApprovalListItem = {
  id: "a1",
  taskId: "t1",
  sessionId: "s1",
  toolName: "Bash",
  scope: "once",
  requestId: "toolu_1",
  operationType: "provider_tool_permission",
  operationPayload: {
    tool_name: "Bash",
    input: { command: 'git add -A && git commit -q -m "x" && git merge feature && curl x' },
  },
  artifactFingerprint: null,
  evidenceRefs: [],
  riskLevel: "high",
  status: "pending",
  requestedAt: "2026-12-24T10:00:00.000Z",
  timeoutAt: new Date(Date.now() + 8 * 60_000).toISOString(),
  decidedAt: null,
  decisionSource: null,
  decisionNote: null,
  taskTitle: "Reminder scheduler",
  sessionTitle: "Reminder scheduler",
  workingDirectory: "/repo",
};

const part = (text: string, outcome: PartVerdict["outcome"], extra: Partial<PartVerdict> = {}) =>
  ({
    text,
    outcome,
    rule: null,
    risk: null,
    riskLevel: null,
    suggestion: text.split(" ").slice(0, 2).join(" "),
    ...extra,
  }) as PartVerdict;

function preview(mode: AutoMode, overrides: Partial<RulePreview> = {}): RulePreview {
  return {
    projectId: "p1",
    projectName: "homeassetmanager",
    mode,
    verdict: {
      analysis: { description: null, actions: [], risks: [], level: "high" },
      matched: [],
      autoAllow: null,
      whyNot: "no allow rule covers: git add -A",
      parts: [
        part("git add -A", "builtin_safe"),
        part('git commit -q -m "x"', "asked", { rule: "git commit *" }),
        part("git merge feature", "not_covered"),
        part("curl x", "risky", { risk: "Uses the network", riskLevel: "medium" }),
        part("bash -c x", "not_covered", {
          suggestion: "bash -c 'x'",
          opaque: true,
          opaqueReason: "bash runs other commands",
        }),
      ],
    },
    blockingAsk: [
      {
        id: "r1",
        projectId: "p1",
        kind: "ask",
        pattern: "git commit *",
        note: null,
        createdAt: "",
      },
    ],
    ...overrides,
  };
}

function respond(mode: AutoMode, after?: (c: RuleCandidate[]) => Partial<RulePreview>) {
  ipc.respond = (command, args) => {
    const a = args as { candidates?: RuleCandidate[] };
    switch (command) {
      case "approval_rule_preview":
        return Promise.resolve(
          a.candidates?.length && after
            ? preview(mode, after(a.candidates))
            : preview(mode, a.candidates?.length ? { blockingAsk: [] } : {}),
        );
      case "approval_rule_add":
      case "approval_rule_delete":
        return Promise.resolve({});
      default:
        return Promise.resolve([]);
    }
  };
}

const calls = (command: string) => ipc.calls.filter((c) => c.command === command);

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("add rules from an approval", () => {
  it("shows the button only on a pending card", () => {
    const onAddRule = () => {};
    const { rerender } = render(<ApprovalCard approval={approval} onAddRule={onAddRule} />);
    expect(screen.getByRole("button", { name: "Add rule…" })).toBeInTheDocument();
    rerender(<ApprovalCard approval={{ ...approval, status: "approved" }} onAddRule={onAddRule} />);
    expect(screen.queryByRole("button", { name: "Add rule…" })).toBeNull();
  });

  it("ticks what blocks the request, never a risky part, by mode", () => {
    expect(pickedAtFirst(part("x", "not_covered"), "low")).toBe(true);
    expect(pickedAtFirst(part("x", "builtin_safe"), "low")).toBe(false);
    expect(pickedAtFirst(part("x", "builtin_safe"), "rules")).toBe(true);
    expect(pickedAtFirst(part("x", "risky"), "rules")).toBe(false);
    expect(pickedAtFirst(part("x", "not_covered", { opaque: true }), "low")).toBe(false);
    expect(pickedAtFirst(part("git push", "not_covered", { riskLevel: "high" }), "rules")).toBe(
      false,
    );
    expect(canPick(part("x", "builtin_safe"), "allow", "low")).toBe(false);
    expect(canPick(part("x", "asked"), "allow", "rules")).toBe(false);
    expect(canPick(part("x", "not_covered", { suggestion: null }), "allow", "rules")).toBe(false);
  });

  it("previews, adds the ticked rules to the project, then allows the request", async () => {
    respond("rules", (c) => ({
      blockingAsk: [],
      verdict: {
        ...preview("rules").verdict,
        autoAllow: `your rule ${c.map((x) => x.pattern).join(", ")}`,
        whyNot: null,
      },
    }));
    const allowed: string[] = [];
    render(
      wrap(
        <AddRuleDialog
          approval={approval}
          onOpenChange={() => {}}
          onAllow={(a) => allowed.push(a.id)}
        />,
      ),
    );
    const list = await screen.findByRole("list", { name: "Parts" });
    const boxes = within(list).getAllByRole("checkbox");
    // git add (safe, Rules mode) and git merge (not covered) are ticked; commit is asked, curl
    // is risky, bash -c has no pattern.
    expect(boxes.map((b) => (b as HTMLInputElement).checked)).toEqual([
      true,
      false,
      true,
      false,
      false,
    ]);
    expect(boxes[1]).toBeDisabled();
    // The part AAOP cannot read can be ticked, but never is at first, and only exactly.
    expect(boxes[4]).toBeEnabled();
    expect(screen.getByLabelText("Pattern for bash -c x")).toHaveAttribute("readonly");
    expect(
      within(list).getByText(/can't check what this runs \(bash runs other commands\)/),
    ).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Pattern for git merge feature"), {
      target: { value: "git merge feature" },
    });
    await waitFor(() =>
      expect(screen.getByLabelText("Next time")).toHaveTextContent(
        /^Next time this exact request is allowed automatically\.$/,
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "Add 2 rules and allow" }));
    await waitFor(() => expect(allowed).toEqual(["a1"]));
    expect(calls("approval_rule_add").map((c) => c.args)).toEqual([
      { projectId: "p1", kind: "allow", pattern: "git add", note: null },
      { projectId: "p1", kind: "allow", pattern: "git merge feature", note: null },
    ]);
  });

  it("warns before allowing a command AAOP cannot check, and adds it exactly", async () => {
    respond("low");
    const allowed: string[] = [];
    render(
      wrap(
        <AddRuleDialog
          approval={approval}
          onOpenChange={() => {}}
          onAllow={(a) => allowed.push(a.id)}
        />,
      ),
    );
    await screen.findByRole("list", { name: "Parts" });
    expect(screen.queryByText(/You are allowing a command AAOP cannot check/)).toBeNull();
    fireEvent.click(screen.getByLabelText("Add a rule for bash -c x"));
    expect(screen.getByText(/You are allowing a command AAOP cannot check/)).toBeInTheDocument();
    // `bash -c x` is not a whole script: no one-off hint.
    expect(screen.queryByText(/rarely sent again/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /and allow anyway$/ }));
    await waitFor(() => expect(allowed).toEqual(["a1"]));
    expect(
      calls("approval_rule_add").map((c) => (c.args as { pattern: string }).pattern),
    ).toContain("bash -c 'x'");
  });

  it("suggests Allow once for a whole inline script", async () => {
    const script = part("python3 -", "not_covered", {
      suggestion: `python3 - <<'EOF' ${"print(1) ".repeat(40)}EOF`,
      opaque: true,
      opaqueReason: "it runs an inline python3 script",
    });
    ipc.respond = (command) =>
      command === "approval_rule_preview"
        ? Promise.resolve(
            preview("low", {
              blockingAsk: [],
              verdict: { ...preview("low").verdict, parts: [script] },
            }),
          )
        : Promise.resolve([]);
    render(wrap(<AddRuleDialog approval={approval} onOpenChange={() => {}} onAllow={() => {}} />));
    expect(
      await screen.findByText(/rarely sent again; Allow once on the card is usually better/),
    ).toBeInTheDocument();
  });

  it("adds to every project without deciding, and refuses a match-all pattern", async () => {
    respond("rules");
    const allowed: string[] = [];
    render(
      wrap(
        <AddRuleDialog
          approval={approval}
          onOpenChange={() => {}}
          onAllow={(a) => allowed.push(a.id)}
        />,
      ),
    );
    await screen.findByRole("list", { name: "Parts" });
    fireEvent.change(screen.getByLabelText("Pattern for git merge feature"), {
      target: { value: "*" },
    });
    expect(screen.getByText(/matching everything/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /only$/ })).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Pattern for git merge feature"), {
      target: { value: "git merge" },
    });
    fireEvent.click(screen.getByRole("tab", { name: "All projects" }));
    fireEvent.click(screen.getByRole("button", { name: "Add 2 rules only" }));
    await waitFor(() => expect(calls("approval_rule_add")).toHaveLength(2));
    expect(
      calls("approval_rule_add").every((c) => (c.args as { projectId: null }).projectId === null),
    ).toBe(true);
    expect(allowed).toEqual([]);
    expect(calls("approval_decide")).toHaveLength(0);
  });

  it("names the always-ask rule in the way and removes it after a second click", async () => {
    respond("rules");
    render(wrap(<AddRuleDialog approval={approval} onOpenChange={() => {}} onAllow={() => {}} />));
    const block = await screen.findByText(/matches your always-ask rule/);
    expect(block).toHaveTextContent("git commit *");
    expect(block).toHaveTextContent("Allow rules never win over it");
    fireEvent.click(screen.getByRole("button", { name: "Remove this rule" }));
    expect(calls("approval_rule_delete")).toHaveLength(0);
    fireEvent.click(screen.getByRole("button", { name: "Confirm removal" }));
    await waitFor(() => expect(calls("approval_rule_delete")).toHaveLength(1));
    expect(calls("approval_rule_delete")[0]?.args).toEqual({ id: "r1" });
  });

  it("says rules do nothing while automatic approval is off", async () => {
    respond("off");
    render(wrap(<AddRuleDialog approval={approval} onOpenChange={() => {}} onAllow={() => {}} />));
    expect(
      await screen.findByText(/Automatic approval is off for this project/),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("button", { name: "Open project settings" }),
    ).toBeInTheDocument();
  });
});
