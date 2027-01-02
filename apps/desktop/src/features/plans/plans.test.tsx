import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { outlineOf, type PlanDetail as Plan, type PlanStep } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { addFiles, baseName, NewPlanDialog } from "./NewPlanDialog";
import { PlanDetail, ReviewPanel, sourcesLabel, stepsNeedingYou } from "./PlanDetail";
import { placeOf } from "./PlanStepLine";
import { PlansPage } from "./PlansPage";
import {
  blockers,
  criticalPath,
  dependencyEdges,
  layoutPlan,
  readySteps,
  STEP_H,
  STEP_W,
} from "./graphLayout";
import { loadPlanView } from "./planView";
import { StepDetailPanel } from "./StepDetailPanel";
import { useApp } from "../../app/store";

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
    reviewSessionId: null,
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
    reviewEnabled: true,
    autoAcceptUnchecked: true,
    autoMerge: false,
    finalReview: true,
    round: 0,
    clarify: null,
    integrationTaskId: "checks1",
    plannerSessionId: null,
    baseCommit: "abc",
    branchName: "aaop/plan-build-it-123456",
    worktreePath: "/tmp/plan",
    createdAt: "2026-12-22T00:00:00.000Z",
    updatedAt: "2026-12-22T00:00:00.000Z",
    milestones: [
      {
        id: "m1",
        planId: "plan1",
        position: 0,
        name: "Base",
        approvedAt: null,
        checkStatus: null,
        checkNote: null,
        round: 0,
        checklist: [],
        checklistDone: [],
      },
      {
        id: "m2",
        planId: "plan1",
        position: 1,
        name: "More",
        approvedAt: null,
        checkStatus: null,
        checkNote: null,
        round: 0,
        checklist: [],
        checklistDone: [],
      },
    ],
    steps: [],
    problems: [],
    currentMilestoneId: "m1",
    messages: [],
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
          maxAutoRetries: 3,
          reviewEnabled: true,
          autoAcceptUnchecked: true,
          autoMerge: false,
          finalReview: true,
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

  it("reads a draft as cards and saves a step edited on its own", async () => {
    const draft = plan({
      status: "draft",
      branchName: null,
      steps: [
        step("a", { acceptanceCriteria: [{ text: "a works", check: "test" }] }),
        step("b", { dependsOn: ["zz"] }),
      ],
      problems: ['step "b" depends on "zz", which does not exist'],
      messages: [
        {
          id: "x1",
          planId: "plan1",
          role: "agent",
          text: "Here is a first cut.",
          note: "Proposed 2 milestone(s), 2 step(s)",
          sessionId: "s1",
          createdAt: "2026-12-22T00:00:00.000Z",
        },
      ],
    });
    ipc.respond = (command) => {
      if (command === "plan_get") return Promise.resolve(draft);
      if (command === "plan_save_steps") return Promise.resolve({ ...draft, problems: [] });
      return Promise.resolve([]);
    };
    render(wrap(<PlanDetail planId="plan1" />));
    expect(await screen.findByText(/depends on "zz"/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Approve plan" })).toBeDisabled();
    expect(screen.getByText("Proposed 2 milestone(s), 2 step(s)")).toBeInTheDocument();

    // A card opens to show the criteria.
    const a = screen.getByRole("article", { name: "Step a" });
    expect(within(a).queryByText("a works")).toBeNull();
    fireEvent.click(within(a).getByRole("button", { expanded: false }));
    expect(within(a).getByText("a works")).toBeInTheDocument();

    // Edit one step and save it: the whole outline is saved at once.
    const b = screen.getByRole("article", { name: "Step b" });
    fireEvent.click(within(b).getByRole("button", { name: "Edit" }));
    const editor = screen.getByRole("article", { name: "Editing b" });
    fireEvent.change(within(editor).getByLabelText(/Depends on/), { target: { value: "a" } });
    fireEvent.click(within(editor).getByRole("button", { name: "Save step" }));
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

  it("sends a message to the planning agent and locks the steps while it works", async () => {
    let current = plan({ status: "draft", branchName: null, steps: [step("a")] });
    ipc.respond = (command) => {
      if (command === "plan_get") return Promise.resolve(current);
      if (command === "plan_discuss") {
        current = {
          ...current,
          status: "drafting",
          plannerSessionId: "s2",
          messages: [
            {
              id: "u1",
              planId: "plan1",
              role: "user",
              text: "Merge a and b",
              note: null,
              sessionId: null,
              createdAt: "2026-12-22T00:00:01.000Z",
            },
          ],
        };
        return Promise.resolve(current);
      }
      return Promise.resolve([]);
    };
    render(wrap(<PlanDetail planId="plan1" />));
    const box = await screen.findByLabelText("Message to the planning agent");
    fireEvent.change(box, { target: { value: "Merge a and b" } });
    fireEvent.click(screen.getByRole("button", { name: /Send/ }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_discuss")?.args).toEqual({
        planId: "plan1",
        message: "Merge a and b",
      }),
    );
    expect(await screen.findByText("The planning agent is working…")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
    expect(screen.getByRole("button", { name: "Approve plan" })).toBeDisabled();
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

  it("turns what the user found at a milestone into a fix step", async () => {
    const waiting = plan({ status: "milestone_review", steps: [step("a", { status: "merged" })] });
    ipc.respond = (command) => {
      if (command === "plan_get") return Promise.resolve(waiting);
      if (command === "project_list") return Promise.resolve([]);
      return Promise.resolve({ ...waiting, status: "active" });
    };
    render(wrap(<PlanDetail planId="plan1" />));
    const needs = await screen.findByRole("region", { name: "Needs you" });
    fireEvent.click(within(needs).getByRole("button", { name: "Request changes…" }));
    const dialog = await screen.findByRole("dialog", { name: "Request changes" });
    const add = within(dialog).getByRole("button", { name: "Add a fix step" });
    expect(add).toBeDisabled();
    fireEvent.change(within(dialog).getByLabelText("What is wrong"), {
      target: { value: "The date picker shows the wrong month." },
    });
    fireEvent.click(add);
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_request_changes")?.args).toEqual({
        planId: "plan1",
        feedback: "The date picker shows the wrong month.",
      }),
    );
    await vi.waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });
  it("shows the reviewer's findings and lets the user fix or merge anyway", async () => {
    const running = plan({
      status: "active",
      steps: [
        step("a", {
          status: "needs_you",
          statusReason: "The reviewer asked for changes.",
          autoRetriesUsed: 2,
          review: {
            verdict: "changes_requested",
            summary: "Missing index",
            findings: [{ file: "db.sql", line: 9, severity: "major", summary: "add an index" }],
          },
        }),
      ],
    });
    ipc.respond = (command) => Promise.resolve(command === "project_list" ? [] : running);
    render(wrap(<PlanDetail planId="plan1" />));
    const card = await screen.findByRole("group", { name: "Step a" });
    expect(within(card).getByText("Reviewer asked for changes")).toBeInTheDocument();
    expect(within(card).getByText("retry 2/2")).toBeInTheDocument();
    expect(within(card).getByText("db.sql:9")).toBeInTheDocument();
    fireEvent.click(within(card).getByRole("button", { name: "Ask the agent to fix" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_fix_step")?.args).toEqual({ stepId: "s-a" }),
    );
    fireEvent.click(within(card).getByRole("button", { name: "Merge anyway" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_merge_step")?.args).toEqual({
        stepId: "s-a",
      }),
    );
  });

  it("asks before approving a milestone whose plan-branch checks fail", async () => {
    const gate = plan({
      status: "milestone_review",
      milestones: [
        {
          id: "m1",
          planId: "plan1",
          position: 0,
          name: "Base",
          approvedAt: null,
          checkStatus: "failed",
          checkNote: "The plan branch fails its checks (failed).",
          round: 0,
          checklist: [],
          checklistDone: [],
        },
        {
          id: "m2",
          planId: "plan1",
          position: 1,
          name: "More",
          approvedAt: null,
          checkStatus: null,
          checkNote: null,
          round: 0,
          checklist: [],
          checklistDone: [],
        },
      ],
      steps: [step("a", { status: "merged" })],
    });
    ipc.respond = (command) => Promise.resolve(command === "project_list" ? [] : gate);
    render(wrap(<PlanDetail planId="plan1" />));
    const card = await screen.findByRole("group", { name: "Milestone gate" });
    expect(
      within(card).getByText("The plan branch fails its checks (failed)."),
    ).toBeInTheDocument();
    expect(within(card).queryByRole("button", { name: "Approve milestone" })).toBeNull();
    fireEvent.click(within(card).getByRole("button", { name: "Re-run checks" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_recheck_milestone")?.args).toEqual({
        planId: "plan1",
      }),
    );
    fireEvent.click(within(card).getByRole("button", { name: "Approve anyway" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Approve anyway" }));
    await vi.waitFor(() =>
      expect(ipc.calls.some((c) => c.command === "plan_approve_milestone")).toBe(true),
    );
  });
  it("warns when the project has no checks", async () => {
    const running = plan({ status: "active", steps: [step("a", { status: "running" })] });
    ipc.respond = (command) => {
      if (command === "plan_get") return Promise.resolve(running);
      if (command === "project_list_verification_commands") return Promise.resolve([]);
      return Promise.resolve([]);
    };
    render(wrap(<PlanDetail planId="plan1" />));
    const banner = await screen.findByRole("status", { name: "No checks" });
    expect(banner).toHaveTextContent("Steps finish unverified");
    expect(within(banner).getByRole("button", { name: "Add checks" })).toBeInTheDocument();
  });
  it("edits the plan's settings after it is created", async () => {
    const running = plan({ status: "active", steps: [step("a", { status: "running" })] });
    ipc.respond = (command) => Promise.resolve(command === "project_list" ? [] : running);
    render(wrap(<PlanDetail planId="plan1" />));
    expect(
      await screen.findByText(/up to 2 at a time · 2 retries per step · reviewer on/),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    expect(useApp.getState().route).toEqual({ name: "plans", planId: "plan1", view: "settings" });
    cleanup();
    render(wrap(<PlanDetail planId="plan1" view="settings" />));
    const page = await screen.findByRole("heading", { name: "Plan settings" });
    expect(page).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText(/Steps running at the same time/), {
      target: { value: "3" },
    });
    fireEvent.change(screen.getByLabelText(/Automatic retries per step/), {
      target: { value: "5" },
    });
    fireEvent.click(screen.getByLabelText(/Review each step/));
    fireEvent.click(screen.getByLabelText(/Merge automatically/));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_update_settings")?.args).toEqual({
        planId: "plan1",
        settings: {
          maxParallel: 3,
          maxAutoRetries: 5,
          reviewEnabled: false,
          autoAcceptUnchecked: true,
          autoMerge: true,
          finalReview: true,
        },
      }),
    );
    // Saved: back to the plan.
    await vi.waitFor(() =>
      expect(useApp.getState().route).toEqual({ name: "plans", planId: "plan1" }),
    );
  });

  it("offers no settings once the plan is done", async () => {
    const done = plan({ status: "done", steps: [step("a", { status: "merged" })] });
    ipc.respond = (command) => Promise.resolve(command === "project_list" ? [] : done);
    render(wrap(<PlanDetail planId="plan1" />));
    await screen.findByText(/steps merged/);
    expect(screen.queryByRole("button", { name: "Settings" })).toBeNull();
  });
});

describe("reopening a done plan", () => {
  const done = () =>
    plan({
      status: "done",
      statusReason: "Every milestone is merged into the plan branch.",
      milestones: plan().milestones.map((m) => ({ ...m, approvedAt: "2026-12-26T00:00:00Z" })),
      steps: [step("a", { status: "merged" }), step("b", { status: "merged", milestoneId: "m2" })],
    });

  it("asks what is missing, then sends it to the planning agent", async () => {
    let current = done();
    ipc.respond = (command, args) => {
      if (command === "plan_get") return Promise.resolve(current);
      if (command === "plan_reopen") {
        current = { ...current, status: "drafting", round: 1 };
        expect((args as { feedback: string }).feedback).toContain("OCR misses dates");
        return Promise.resolve(current);
      }
      return Promise.resolve([]);
    };
    render(wrap(<PlanDetail planId="plan1" />));
    fireEvent.click(await screen.findByRole("button", { name: "Reopen with changes…" }));
    const dialog = await screen.findByRole("dialog");
    const send = within(dialog).getByRole("button", { name: "Reopen and plan" });
    expect(send).toBeDisabled();
    fireEvent.change(within(dialog).getByLabelText("What is missing, or what to add"), {
      target: { value: "The OCR misses dates; add export." },
    });
    const ask = within(dialog).getByRole("checkbox", { name: /Ask me questions first/ });
    expect(ask).not.toBeChecked();
    fireEvent.click(send);
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_reopen")?.args).toMatchObject({
        clarifyFirst: false,
      }),
    );
  });

  it("asks questions first by default when the plan has requirements", async () => {
    const current = {
      ...done(),
      clarify: {
        state: "done",
        sessionId: null,
        coverage: [],
        rounds: [],
        requirements: "# Requirements",
        note: null,
      },
    } as Plan;
    ipc.respond = (command) => {
      if (command === "plan_get") return Promise.resolve(current);
      return Promise.resolve(command === "plan_reopen" ? { ...current, status: "drafting" } : []);
    };
    render(wrap(<PlanDetail planId="plan1" />));
    fireEvent.click(await screen.findByRole("button", { name: "Reopen with changes…" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("checkbox", { name: /Ask me questions first/ })).toBeChecked();
    fireEvent.change(within(dialog).getByLabelText("What is missing, or what to add"), {
      target: { value: "Add export." },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Reopen and plan" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_reopen")?.args).toMatchObject({
        clarifyFirst: true,
      }),
    );
  });

  it("shows finished milestones locked in the new draft, and can drop the new ones", async () => {
    const base = done();
    const draft: Plan = {
      ...base,
      status: "draft",
      round: 1,
      milestones: [
        ...base.milestones,
        {
          id: "m3",
          planId: "plan1",
          position: 2,
          name: "M3 Fix what you found",
          approvedAt: null,
          checkStatus: null,
          checkNote: null,
          round: 1,
          checklist: [],
          checklistDone: [],
        },
      ],
      steps: [...base.steps, step("c", { milestoneId: "m3", taskId: null })],
    };
    ipc.respond = (command) => {
      if (command === "plan_get") return Promise.resolve(draft);
      if (command === "plan_discard_reopen") return Promise.resolve({ ...base });
      return Promise.resolve([]);
    };
    render(wrap(<PlanDetail planId="plan1" />));
    expect(
      await screen.findByText(/Done in earlier rounds · 2 milestone\(s\), 2 step\(s\)/),
    ).toBeInTheDocument();
    expect(screen.getByText("Reopened · round 1")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Approve new milestones" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Discard changes" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Discard changes" }));
    await vi.waitFor(() =>
      expect(ipc.calls.some((c) => c.command === "plan_discard_reopen")).toBe(true),
    );
  });
});

describe("acceptance criteria and checklists", () => {
  it("edits how each criterion is checked and the milestone checklist", async () => {
    const draft = plan({
      status: "draft",
      branchName: null,
      steps: [
        step("a", {
          acceptanceCriteria: [
            { text: "`npm test` covers the parser", check: "test" },
            { text: "Looks right on an iPhone SE", check: "you" },
          ],
        }),
      ],
    });
    ipc.respond = (command, args) => {
      if (command === "plan_get") return Promise.resolve(draft);
      if (command === "plan_save_steps") return Promise.resolve(draft);
      return Promise.resolve(args ? [] : []);
    };
    render(wrap(<PlanDetail planId="plan1" />));
    // The check is shown next to each criterion.
    fireEvent.click(await screen.findByText("Step a"));
    expect(await screen.findByText("Test")).toBeInTheDocument();
    expect(screen.getByText("You")).toBeInTheDocument();
    // Edit: change the second criterion to the reviewer and save.
    fireEvent.click(screen.getAllByRole("button", { name: "Edit" })[0] as HTMLElement);
    fireEvent.change(screen.getByLabelText("How criterion 2 is checked"), {
      target: { value: "review" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save step" }));
    await vi.waitFor(() => {
      const saved = ipc.calls.find((c) => c.command === "plan_save_steps")?.args as {
        outline: { milestones: { steps: { acceptanceCriteria: { check: string }[] }[] }[] };
      };
      expect(saved.outline.milestones[0]?.steps[0]?.acceptanceCriteria.map((c) => c.check)).toEqual(
        ["test", "review"],
      );
    });
    // The milestone checklist is edited one item per line.
    fireEvent.click(screen.getAllByRole("button", { name: "Edit checklist" })[0] as HTMLElement);
    fireEvent.change(screen.getByLabelText("Milestone checklist"), {
      target: { value: "Open the app\n\nAdd an asset from a real invoice" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await vi.waitFor(() => {
      const last = ipc.calls.filter((c) => c.command === "plan_save_steps").at(-1)?.args as {
        outline: { milestones: { checklist?: string[] }[] };
      };
      expect(last.outline.milestones[0]?.checklist).toEqual([
        "Open the app",
        "Add an asset from a real invoice",
      ]);
    });
  });

  it("lists what to try at the milestone review, and the reviewer's answer per criterion", async () => {
    const base = plan();
    const gate = plan({
      status: "milestone_review",
      currentMilestoneId: "m1",
      milestones: base.milestones.map((m, i) =>
        i === 0 ? { ...m, checklist: ["Open the app on a phone"] } : m,
      ),
      steps: [
        step("a", {
          status: "merged",
          acceptanceCriteria: [{ text: "Scanning a real serial fills the field", check: "you" }],
          review: {
            verdict: "changes_requested",
            summary: "One criterion is not met.",
            findings: [],
            criteria: [
              { id: "AC1", met: true, note: "The parser test covers it." },
              { id: "AC2", met: false, note: "Errors do not name the line." },
            ],
          },
        }),
      ],
    });
    ipc.respond = (command) =>
      Promise.resolve(command === "plan_get" ? gate : command === "project_list" ? [] : []);
    render(wrap(<PlanDetail planId="plan1" />));
    const list = await screen.findByRole("group", {
      name: /Try it yourself before approving · 0\/2/,
    });
    expect(within(list).getByText("Open the app on a phone")).toBeInTheDocument();
    expect(within(list).getByText("Scanning a real serial fills the field")).toBeInTheDocument();
    fireEvent.click(within(list).getAllByRole("checkbox")[0] as HTMLElement);
    expect(screen.getByRole("group", { name: /1\/2/ })).toBeInTheDocument();
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_set_checklist_done")?.args).toEqual({
        milestoneId: "m1",
        items: ["Open the app on a phone"],
      }),
    );
  });

  it("shows the reviewer's answer for each criterion", () => {
    render(
      <ReviewPanel
        review={{
          verdict: "changes_requested",
          summary: "One criterion is not met.",
          findings: [],
          criteria: [
            { id: "AC1", met: true, note: "The parser test covers it." },
            { id: "AC2", met: false, note: "Errors do not name the line." },
          ],
        }}
      />,
    );
    const list = screen.getByRole("list", { name: "Acceptance criteria" });
    expect(within(list).getByLabelText("met")).toHaveTextContent("✓");
    expect(within(list).getByLabelText("not met")).toHaveTextContent("✗");
    expect(within(list).getByText("Errors do not name the line.")).toBeInTheDocument();
  });
});

describe("clarify before planning", () => {
  const fresh = () => plan({ status: "draft", branchName: null, steps: [] });
  const round = {
    questions: [
      {
        id: "q1",
        topic: "Users",
        question: "Who uses it?",
        why: "Sharing needs accounts",
        options: [
          { label: "Just me", description: "" },
          { label: "A family", description: "Shared budget" },
        ],
        recommended: 0,
        multi: false,
      },
      {
        id: "q2",
        topic: "Data",
        question: "Which currencies?",
        why: "",
        options: [],
        recommended: null,
        multi: false,
      },
      {
        id: "q3",
        topic: "Data",
        question: "Where is data kept?",
        why: "",
        options: [{ label: "On the phone", description: "" }],
        recommended: 0,
        multi: false,
      },
    ],
    answers: {},
  };

  it("offers to ask first or skip, and shows the stage", async () => {
    ipc.respond = (command) =>
      Promise.resolve(command === "plan_get" ? fresh() : command === "project_list" ? [] : {});
    render(wrap(<PlanDetail planId="plan1" />));
    expect(
      await screen.findByRole("button", { name: "Ask me questions first" }),
    ).toBeInTheDocument();
    const stages = screen.getByRole("list", { name: "Plan stages" });
    expect(within(stages).getByText("Clarify")).toHaveAttribute("aria-current", "step");
    fireEvent.click(screen.getByRole("button", { name: "Skip, plan now" }));
    await vi.waitFor(() =>
      expect(ipc.calls.some((c) => c.command === "plan_skip_clarify")).toBe(true),
    );
  });

  it("answers with a choice, in the user's words, or leaves it to the agent", async () => {
    const asking = {
      ...fresh(),
      clarify: {
        state: "asking" as const,
        sessionId: null,
        rounds: [round],
        coverage: [{ area: "Users", state: "missing" as const }],
        requirements: null,
        note: null,
      },
    };
    ipc.respond = (command) =>
      Promise.resolve(command === "plan_get" ? asking : command === "project_list" ? [] : asking);
    render(wrap(<PlanDetail planId="plan1" />));
    expect(await screen.findByText("Users · Missing")).toBeInTheDocument();
    expect(screen.getAllByText("Recommended")).toHaveLength(2);
    fireEvent.click(screen.getByRole("radio", { name: /A family/ }));
    fireEvent.change(screen.getByLabelText("Other answer: Which currencies?"), {
      target: { value: "VND and USD" },
    });
    const delegate = screen.getAllByRole("checkbox", {
      name: /Let the agent decide/,
    })[2] as HTMLElement;
    fireEvent.click(delegate);
    expect(screen.getByText(/3\/3 answered/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Send answers" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_answer_questions")?.args).toEqual({
        planId: "plan1",
        answers: {
          q1: { choice: [1], other: "", useOther: true, delegate: false },
          q2: { choice: [], other: "VND and USD", useOther: true, delegate: false },
          q3: { choice: [], other: "", useOther: false, delegate: true },
        },
        finish: false,
      }),
    );
  });

  it("edits the requirements and plans from them", async () => {
    const done = {
      ...fresh(),
      clarify: {
        state: "done" as const,
        sessionId: null,
        rounds: [round],
        coverage: [],
        requirements: "# Requirements\n\n## Goal\nTrack spending.\n\n## Assumptions\n- VND only",
        note: null,
      },
    };
    ipc.respond = (command) =>
      Promise.resolve(command === "plan_get" ? done : command === "project_list" ? [] : done);
    render(wrap(<PlanDetail planId="plan1" />));
    const box = await screen.findByLabelText("Requirements");
    const plan_ = screen.getByRole("button", { name: "Plan from these requirements" });
    expect(plan_).toBeEnabled();
    fireEvent.change(box, { target: { value: "# Requirements\n\n## Goal\nFamily spending." } });
    expect(plan_).toBeDisabled();
    expect(screen.getByText(/No Assumptions section/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_save_requirements")?.args).toEqual({
        planId: "plan1",
        text: "# Requirements\n\n## Goal\nFamily spending.",
      }),
    );
  });

  it("keeps questions apart across rounds, and adds the user's words to a choice", async () => {
    const q = (id: string, question: string) => ({
      id,
      topic: "Scope",
      question,
      why: "",
      options: [
        { label: "Formula", description: "" },
        { label: "AI", description: "" },
      ],
      recommended: 0,
      multi: false,
    });
    const asking = {
      ...fresh(),
      clarify: {
        state: "asking" as const,
        sessionId: null,
        // Round 2 reuses round 1's ids, as a real interviewer did.
        rounds: [
          {
            questions: [q("q1", "Old question?")],
            answers: { q1: { choice: [1], other: "", useOther: true, delegate: false } },
          },
          { questions: [q("q1", "Prediction?"), q("q2", "Pricing?")], answers: {} },
        ],
        coverage: [],
        requirements: null,
        note: null,
      },
    };
    ipc.respond = (command) =>
      Promise.resolve(command === "plan_get" ? asking : command === "project_list" ? [] : asking);
    render(wrap(<PlanDetail planId="plan1" />));
    const prediction = await screen.findByRole("group", { name: "Prediction?" });
    const pricing = screen.getByRole("group", { name: "Pricing?" });
    const old = screen.getByRole("group", { name: "Old question?" });
    fireEvent.click(within(prediction).getByRole("radio", { name: /Formula/ }));
    fireEvent.click(within(pricing).getByRole("radio", { name: /AI/ }));
    expect(within(prediction).getByRole("radio", { name: /Formula/ })).toBeChecked();
    expect(within(pricing).getByRole("radio", { name: /AI/ })).toBeChecked();
    expect(within(old).getByRole("radio", { name: /AI/ })).toBeChecked();
    // Words in Other go with the choice, and tick its box.
    const other = within(prediction).getByLabelText("Other answer: Prediction?");
    fireEvent.change(other, { target: { value: "Formula first\nAI later" } });
    expect(within(prediction).getByRole("checkbox", { name: "Other / add details" })).toBeChecked();
    expect(within(prediction).getByRole("radio", { name: /Formula/ })).toBeChecked();
    expect(within(prediction).getByText("Sent: Formula + your note")).toBeInTheDocument();
    expect(other.tagName).toBe("TEXTAREA");
    // Unticked: kept, not sent.
    fireEvent.click(within(prediction).getByRole("checkbox", { name: "Other / add details" }));
    expect(within(prediction).getByText("Sent: Formula")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Send answers" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_answer_questions")?.args).toMatchObject({
        answers: {
          q1: { choice: [0], other: "Formula first\nAI later", useOther: false },
          q2: { choice: [1] },
        },
      }),
    );
  });
});

describe("plan graph", () => {
  const graphPlan = () =>
    plan({
      status: "active",
      steps: [
        step("a", { status: "merged" }),
        step("b", { dependsOn: ["a"], status: "running", autoRetriesUsed: 2 }),
        step("c", { dependsOn: ["a"], status: "pending" }),
        // "a" is implied through b and c: a redundant edge.
        step("d", { dependsOn: ["a", "b", "c"], status: "pending", milestoneId: "m2" }),
        step("e", { dependsOn: ["d", "a"], status: "pending", milestoneId: "m2" }),
      ],
    });

  it("marks dependencies implied by a longer chain as redundant", () => {
    const edges = dependencyEdges(graphPlan());
    const redundant = edges.filter((e) => e.redundant).map((e) => e.id);
    expect(redundant.sort()).toEqual(["s-a->s-d", "s-a->s-e"]);
    expect(edges.find((e) => e.id === "s-b->s-d")?.redundant).toBe(false);
  });

  it("lays milestones out as columns in order, each holding its own steps", () => {
    const layout = layoutPlan(graphPlan());
    expect(layout.columns.map((c) => c.id)).toEqual(["m1", "m2"]);
    const [m1, m2] = layout.columns;
    expect((m2?.x ?? 0) >= (m1?.x ?? 0) + (m1?.width ?? 0)).toBe(true);
    for (const g of layout.steps) {
      const col = layout.columns.find((c) => c.id === g.step.milestoneId);
      expect(g.x).toBeGreaterThanOrEqual(col?.x ?? Infinity);
      expect(g.x + STEP_W).toBeLessThanOrEqual((col?.x ?? 0) + (col?.width ?? 0));
    }
    for (const a of layout.steps)
      for (const b of layout.steps)
        if (a !== b)
          expect(
            a.x + STEP_W <= b.x ||
              b.x + STEP_W <= a.x ||
              a.y + STEP_H <= b.y ||
              b.y + STEP_H <= a.y,
          ).toBe(true);
    // A step sits below what it depends on in its column; later milestones are to the right.
    const at = (id: string) => layout.steps.find((g) => g.id === id);
    expect(at("s-b")?.y ?? 0).toBeGreaterThan(at("s-a")?.y ?? 0);
    expect(at("s-c")?.y ?? 0).toBeGreaterThan(at("s-a")?.y ?? 0);
    expect(at("s-e")?.y ?? 0).toBeGreaterThan(at("s-d")?.y ?? 0);
    expect(at("s-d")?.x ?? 0).toBeGreaterThan(at("s-a")?.x ?? 0);
    const route = (id: string) => layout.edges.find((e) => e.id === id)?.route;
    expect(route("s-a->s-b")).toBe("down");
    expect(route("s-a->s-c")).toBe("side");
    expect(route("s-b->s-d")).toBe("across");
  });

  it("fades milestones finished in an earlier round", () => {
    const p = graphPlan();
    const reopened = {
      ...p,
      round: 1,
      milestones: p.milestones.map((m, i) => (i === 0 ? { ...m, approvedAt: "2026-12-26" } : m)),
    };
    expect(layoutPlan(reopened).columns.map((c) => c.faded)).toEqual([true, false]);
  });

  it("finds steps ready to start and the longest chain left", () => {
    const p = graphPlan();
    expect([...readySteps(p)]).toEqual(["s-c"]);
    const path = criticalPath(p);
    expect(path.ids).toEqual(["s-b", "s-d", "s-e"]);
    expect(path.edges.has("s-d->s-e")).toBe(true);
    const done = plan({ steps: [step("a", { status: "merged" })] });
    expect(criticalPath(done).ids).toEqual([]);
  });

  it("follows what a step waits for back through unfinished steps", () => {
    const p = graphPlan();
    const e = blockers(p, "s-e");
    expect([...e.ids].sort()).toEqual(["s-b", "s-c", "s-d"]);
    expect(e.reason).toBe("e waits for d, which has not started.");
    expect(blockers(p, "s-b").reason).toBe("b waits for no other step and is retrying (2).");
  });

  it("switches to the graph, remembers it, and opens a step's details", async () => {
    globalThis.ResizeObserver ??= class {
      observe() {}
      unobserve() {}
      disconnect() {}
    } as unknown as typeof ResizeObserver;
    localStorage.clear();
    const p = graphPlan();
    ipc.respond = (command) =>
      Promise.resolve(command === "plan_get" ? p : command === "project_list" ? [] : p);
    render(wrap(<PlanDetail planId="plan1" />));
    const group = await screen.findByRole("tablist", { name: "Show steps as" });
    expect(loadPlanView("plan1")).toBe("list");
    fireEvent.click(within(group).getByRole("tab", { name: "Graph" }));
    expect(await screen.findByRole("figure", { name: "Plan graph" })).toBeInTheDocument();
    expect(loadPlanView("plan1")).toBe("graph");
    expect(loadPlanView("other")).toBe("list");
    expect(
      await screen.findByText(/1 ready to start · 1 running · 0 need you/),
    ).toBeInTheDocument();
  });

  it("shows a step in full with the actions it needs", async () => {
    const p = plan({
      status: "active",
      steps: [
        step("a", { status: "merged" }),
        step("b", { dependsOn: ["a"], status: "awaiting_merge", statusReason: "Checks passed." }),
        step("c", { dependsOn: ["b"], status: "pending" }),
      ],
    });
    const b = p.steps[1] as PlanStep;
    const onClose = vi.fn();
    const onSelect = vi.fn();
    ipc.respond = () => Promise.resolve(p);
    render(wrap(<StepDetailPanel plan={p} step={b} onClose={onClose} onSelect={onSelect} />));
    const panel = screen.getByRole("complementary", { name: "Step b details" });
    expect(within(panel).getByText("Checks passed.")).toBeInTheDocument();
    expect(within(panel).getByText("Depends on · 1")).toBeInTheDocument();
    expect(within(panel).getByText("Needed by · 1")).toBeInTheDocument();
    fireEvent.click(within(panel).getByRole("button", { name: /Merge into/ }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_merge_step")?.args).toEqual({
        stepId: "s-b",
      }),
    );
    const link = within(panel)
      .getAllByRole("button")
      .find((el) => el.querySelector(".mono")?.textContent === "c");
    expect(link).toBeDefined();
    if (link) fireEvent.click(link);
    expect(onSelect).toHaveBeenCalledWith("s-c");
    fireEvent.click(within(panel).getByRole("button", { name: "Close details" }));
    expect(onClose).toHaveBeenCalled();
  });
});

describe("folding the plan list and the discussion", () => {
  it("folds the plan list into icons that still switch plans", async () => {
    localStorage.clear();
    const a = plan({ id: "p1", title: "Skill Decay Tracker", status: "draft" });
    const b = plan({
      id: "p2",
      title: "Shoe Wear Tracker",
      status: "milestone_review",
      steps: [step("a", { status: "merged" })],
    });
    ipc.respond = (command, args) => {
      if (command === "plan_list") return Promise.resolve([a, b]);
      if (command === "plan_get")
        return Promise.resolve((args as { planId: string }).planId === "p2" ? b : a);
      return Promise.resolve([]);
    };
    render(wrap(<PlansPage planId="p1" />));
    fireEvent.click(await screen.findByRole("button", { name: "Hide plan list" }));
    const rail = screen.getByRole("region", { name: "Plan list" });
    const other = await within(rail).findByRole("button", {
      name: /Shoe Wear Tracker · 1\/1 · 1 need you/,
    });
    expect(within(rail).getByRole("button", { name: /Skill Decay Tracker/ })).toHaveAttribute(
      "aria-current",
      "true",
    );
    fireEvent.click(other);
    expect(useApp.getState().route).toMatchObject({ name: "plans", planId: "p2" });
    expect(localStorage.getItem("aaop.pane.plans.collapsed")).toBe("1");
  });

  it("folds the discussion into a rail that shows new messages", async () => {
    localStorage.clear();
    let current = plan({
      status: "draft",
      steps: [step("a", { status: "pending" })],
      messages: [
        {
          id: "1",
          planId: "plan1",
          role: "user",
          text: "hi",
          note: null,
          createdAt: "x",
          sessionId: null,
        },
      ],
    } as Partial<Plan>);
    ipc.respond = (command) =>
      Promise.resolve(command === "plan_get" ? current : command === "project_list" ? [] : current);
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={client}>
        <PlanDetail planId="plan1" />
      </QueryClientProvider>,
    );
    fireEvent.click(await screen.findByRole("button", { name: "Hide discussion" }));
    expect(screen.getByRole("img", { name: "1 message(s)" })).toBeInTheDocument();
    current = {
      ...current,
      messages: [
        ...current.messages,
        {
          id: "2",
          planId: "plan1",
          role: "agent",
          text: "ok",
          note: null,
          createdAt: "y",
          sessionId: null,
        },
      ],
    } as Plan;
    await act(() => client.invalidateQueries());
    expect(
      await screen.findByRole("img", { name: "2 message(s), new since you hid it" }),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Show discussion/ }));
    expect(
      screen.getByRole("heading", { name: "Discuss with the planning agent" }),
    ).toBeInTheDocument();
  });
});

describe("editing a draft on the graph", () => {
  const draft = () =>
    plan({
      status: "draft",
      steps: [
        step("a", { title: "Sign in", objective: "Sign in with email" }),
        step("b", {
          dependsOn: ["a"],
          title: "Delete account",
          objective: "Let a signed-in user delete the account",
        }),
        step("c", { dependsOn: ["b"], milestoneId: "m2", title: "Export" }),
      ],
    });

  it("edits from the step details and saves each change", async () => {
    const p = draft();
    const applied: unknown[] = [];
    const editor = {
      outline: outlineOf(p),
      locked: new Set<number>(),
      apply: (r: unknown) => applied.push(r),
      addStep: vi.fn(),
      undo: null,
      notice: null,
      dismiss: vi.fn(),
    };
    render(
      wrap(
        <StepDetailPanel
          plan={p}
          step={p.steps[1] as PlanStep}
          onClose={vi.fn()}
          onSelect={vi.fn()}
          editor={editor}
        />,
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "Stop waiting for a" }));
    expect(applied[0]).toMatchObject({ ok: true, info: "b no longer waits for a." });
    expect((applied[0] as { warning: string }).warning).toMatch(/both talk about/);
    fireEvent.change(screen.getByRole("combobox", { name: "Milestone" }), {
      target: { value: "1" },
    });
    expect(applied[1]).toMatchObject({
      ok: true,
      info: expect.stringMatching(/b moved to milestone 2/),
    });
    fireEvent.click(screen.getByRole("button", { name: "Remove step…" }));
    expect(screen.getByText("1 step(s) wait for it.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Remove step" }));
    expect(applied[2]).toMatchObject({ ok: true, info: "b removed." });
  });

  it("offers editing only while the plan is a draft", () => {
    const p = { ...draft(), status: "active" as const };
    render(
      wrap(
        <StepDetailPanel
          plan={p}
          step={p.steps[1] as PlanStep}
          onClose={vi.fn()}
          onSelect={vi.fn()}
        />,
      ),
    );
    expect(screen.queryByRole("region", { name: "Edit this step" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Stop waiting for a" })).not.toBeInTheDocument();
  });
});
