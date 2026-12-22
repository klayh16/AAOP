import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PlanDetail as Plan, PlanStep } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { addFiles, baseName, NewPlanDialog } from "./NewPlanDialog";
import { PlanDetail, sourcesLabel, stepsNeedingYou } from "./PlanDetail";
import { placeOf } from "./PlanStepLine";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));
const pick = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: pick }));

function wrap(children: ReactNode) {
  return (
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      {children}
    </QueryClientProvider>
  );
}

function step(key: string, overrides: Partial<PlanStep> = {}): PlanStep {
  return {
    id: `s-${key}`,
    planId: "plan1",
    milestoneId: "m1",
    position: 0,
    key,
    title: `Step ${key}`,
    objective: "do it",
    sections: [],
    constraints: [],
    acceptanceCriteria: [],
    dependsOn: [],
    taskId: `t-${key}`,
    status: "pending",
    statusReason: null,
    autoRetriesUsed: 0,
    orchestratedSessionId: null,
    snapshotCommit: null,
    mergeCommit: null,
    review: null,
    updatedAt: "2026-12-22T00:00:00.000Z",
    ...overrides,
  };
}

function plan(overrides: Partial<Plan> = {}): Plan {
  return {
    id: "plan1",
    projectId: "p1",
    title: "Build it",
    sourcePath: "docs/plan/DESIGN.md",
    brief: "",
    documents: ["docs/plan/DESIGN.md"],
    provider: "claude_code",
    status: "active",
    statusReason: null,
    maxParallel: 2,
    maxAutoRetries: 2,
    plannerSessionId: null,
    baseCommit: "abc",
    branchName: "aaop/plan-build-it-123456",
    worktreePath: "/tmp/plan",
    createdAt: "2026-12-22T00:00:00.000Z",
    updatedAt: "2026-12-22T00:00:00.000Z",
    milestones: [
      { id: "m1", planId: "plan1", position: 0, name: "Base", approvedAt: null },
      { id: "m2", planId: "plan1", position: 1, name: "More", approvedAt: null },
    ],
    steps: [],
    problems: [],
    currentMilestoneId: "m1",
    ...overrides,
  };
}

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("plans", () => {
  it("orders what needs the user and finds a task's place", () => {
    const p = plan({
      steps: [
        step("a", { status: "with_you" }),
        step("b", { status: "awaiting_merge" }),
        step("c", { status: "running" }),
        step("d", { status: "conflict", milestoneId: "m2" }),
      ],
    });
    expect(stepsNeedingYou(p).map((s) => s.key)).toEqual(["b", "d", "a"]);
    const place = placeOf([p], "t-d");
    expect(place).toMatchObject({ milestone: 2, milestones: 2, index: 1, count: 1 });
    expect(placeOf([p], "other")).toBeNull();
  });

  it("lists imported files once and names what a plan is built from", () => {
    expect(addFiles(["/a/x.md"], ["/a/x.md", "/b/y.md"])).toEqual(["/a/x.md", "/b/y.md"]);
    expect(addFiles(["/a/x.md"], null)).toEqual(["/a/x.md"]);
    expect(baseName("/Users/me/specs/TDS.md")).toBe("TDS.md");
    expect(sourcesLabel(plan({ documents: ["docs/plan/TDS.md", "docs/plan/BRIEF.md"] }))).toBe(
      "TDS.md, your description",
    );
  });

  it("creates a plan for a new project from a description, or from imported files", async () => {
    const project = { id: "new1", name: "word-app", isGit: true, archivedAt: null };
    ipc.respond = (command) => {
      if (command === "project_list") return Promise.resolve([]);
      if (command === "project_create") return Promise.resolve(project);
      if (command === "plan_create") return Promise.resolve(plan({ id: "plan9" }));
      return Promise.resolve([]);
    };
    render(wrap(<NewPlanDialog open onOpenChange={() => undefined} />));
    const create = await screen.findByRole("button", { name: "Create plan" });
    // No Git project yet: a new one is offered.
    pick.mockResolvedValueOnce("/Users/me/code");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
    await screen.findByDisplayValue("/Users/me/code");
    fireEvent.change(screen.getByLabelText("Project name"), { target: { value: "word-app" } });
    fireEvent.change(screen.getByLabelText("Title"), { target: { value: "First version" } });
    expect(create).toBeDisabled();
    expect(screen.getByText("Import a document or describe what to build.")).toBeInTheDocument();

    pick.mockResolvedValueOnce(["/Users/me/specs/a.md", "/tmp/b.md"]);
    fireEvent.click(screen.getByRole("button", { name: "Import files…" }));
    expect(await screen.findByText("a.md")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Remove b.md" }));
    expect(screen.queryByText("b.md")).toBeNull();
    fireEvent.change(screen.getByLabelText("Describe it"), { target: { value: "Keep it small." } });
    expect(create).toBeEnabled();
    fireEvent.click(create);
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_create")?.args).toEqual({
        input: {
          projectId: "new1",
          title: "First version",
          documents: ["/Users/me/specs/a.md"],
          brief: "Keep it small.",
          maxParallel: 2,
        },
      }),
    );
    expect(ipc.calls.find((c) => c.command === "project_create")?.args).toEqual({
      parentDir: "/Users/me/code",
      name: "word-app",
    });
  });

  it("shows why the file picker failed", async () => {
    ipc.respond = () => Promise.resolve([]);
    render(wrap(<NewPlanDialog open onOpenChange={() => undefined} />));
    pick.mockRejectedValueOnce(new Error("dialog not allowed"));
    fireEvent.click(await screen.findByRole("button", { name: "Import files…" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("dialog not allowed");
  });

  it("edits a draft: approval waits for saved steps without problems", async () => {
    const draft = plan({
      status: "draft",
      branchName: null,
      steps: [step("a"), step("b", { dependsOn: ["zz"] })],
      problems: ['step "b" depends on "zz", which does not exist'],
    });
    ipc.respond = (command, args) => {
      if (command === "plan_get") return Promise.resolve(draft);
      if (command === "plan_save_steps") return Promise.resolve({ ...draft, problems: [] });
      void args;
      return Promise.resolve([]);
    };
    render(wrap(<PlanDetail planId="plan1" />));
    expect(await screen.findByText(/depends on "zz"/)).toBeInTheDocument();
    const approve = screen.getByRole("button", { name: "Approve plan" });
    expect(approve).toBeDisabled();
    const b = screen.getByRole("group", { name: "Step b" });
    fireEvent.change(within(b).getByLabelText(/Depends on/), { target: { value: "a" } });
    const save = screen.getByRole("button", { name: "Save steps" });
    expect(save).toBeEnabled();
    fireEvent.click(save);
    await vi.waitFor(() => {
      const call = ipc.calls.find((c) => c.command === "plan_save_steps");
      expect(call?.args).toMatchObject({
        planId: "plan1",
        outline: {
          milestones: [
            { name: "Base", steps: [{ key: "a" }, { key: "b", dependsOn: ["a"] }] },
            { name: "More", steps: [] },
          ],
        },
      });
    });
  });

  it("asks the user to merge checked steps and to approve a milestone", async () => {
    const running = plan({
      status: "milestone_review",
      steps: [
        step("a", { status: "awaiting_merge", statusReason: "Checks passed." }),
        step("b", { status: "merged" }),
      ],
    });
    ipc.respond = (command) => {
      if (command === "plan_get") return Promise.resolve(running);
      if (command === "project_list") return Promise.resolve([]);
      return Promise.resolve(running);
    };
    render(wrap(<PlanDetail planId="plan1" />));
    const needs = await screen.findByRole("region", { name: "Needs you" });
    fireEvent.click(within(needs).getByRole("button", { name: /Merge into aaop\/plan-build-it/ }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_merge_step")?.args).toEqual({
        stepId: "s-a",
      }),
    );
    fireEvent.click(within(needs).getByRole("button", { name: "Approve milestone" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_approve_milestone")?.args).toEqual({
        planId: "plan1",
      }),
    );
    expect(screen.getByText("1/2 merged · current")).toBeInTheDocument();
  });
});
