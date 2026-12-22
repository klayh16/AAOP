import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PlanDetail as Plan, PlanStep } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { relativeTo } from "./NewPlanDialog";
import { PlanDetail, stepsNeedingYou } from "./PlanDetail";
import { placeOf } from "./PlanStepLine";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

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
    sourcePath: "DESIGN.md",
    notes: "",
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

  it("keeps the design document inside the project", () => {
    expect(relativeTo("/repo", "/repo/docs/TDS.md")).toBe("docs/TDS.md");
    expect(relativeTo("/repo/", "/repo/TDS.md")).toBe("TDS.md");
    expect(relativeTo("/repo", "/elsewhere/TDS.md")).toBeNull();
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
