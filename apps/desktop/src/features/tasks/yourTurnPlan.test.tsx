import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PlanDetail, PlanStep } from "../../lib/api";
import { task } from "../../test/fixtures";
import { ipc } from "../../test/tauri-mock";
import { PlanStepLine, stepHold, type StepPlace } from "../plans/PlanStepLine";
import { YourTurn } from "./YourTurn";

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

function place(planStatus: PlanDetail["status"], step: Partial<PlanStep> = {}): StepPlace {
  const s = {
    id: "st1",
    status: "with_you",
    orchestratedSessionId: "s1",
    autoRetriesUsed: 0,
    review: null,
    ...step,
  } as PlanStep;
  return {
    plan: { id: "plan1", title: "MVP", status: planStatus, maxAutoRetries: 2 } as PlanDetail,
    step: s,
    milestone: 4,
    milestones: 4,
    index: 2,
    count: 3,
  };
}

const waiting = task({
  status: "waiting_for_input",
  projectId: "p1",
  primarySession: { id: "s1", status: "completed", title: "t", providerSessionId: "x" } as never,
});

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("why a plan step waits for you", () => {
  it("tells the four cases apart", () => {
    expect(stepHold(place("paused"), "s1")).toBe("paused-ours");
    expect(stepHold(place("paused"), "other")).toBe("paused-yours");
    expect(stepHold(place("milestone_review"), "s1")).toBe("milestone");
    expect(stepHold(place("active"), "other")).toBe("taken-over");
    expect(stepHold(place("active"), "s1")).toBeNull();
    expect(stepHold(place("active", { status: "running" }), "other")).toBeNull();
  });

  it("offers to resume a paused plan, which then finishes the turn", async () => {
    ipc.respond = (command) =>
      Promise.resolve(command === "plan_set_paused" ? { id: "plan1" } : []);
    render(wrap(<YourTurn task={waiting} place={place("paused")} />));
    expect(screen.getByRole("status")).toHaveTextContent(
      "The plan is paused, so AAOP won't finish this turn for you.",
    );
    fireEvent.click(screen.getByRole("button", { name: "Resume plan" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "plan_set_paused")?.args).toEqual({
        planId: "plan1",
        paused: false,
      }),
    );
  });

  it("says when the user took the step over, without a resume button", () => {
    render(
      wrap(<YourTurn task={waiting} place={place("active", { orchestratedSessionId: "s0" })} />),
    );
    expect(screen.getByRole("status")).toHaveTextContent("AAOP leaves finishing to you");
    expect(screen.queryByRole("button", { name: "Resume plan" })).toBeNull();
  });

  it("says nothing extra while the plan runs normally", () => {
    render(wrap(<YourTurn task={waiting} place={place("active", { status: "running" })} />));
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("marks a paused plan on the step line", () => {
    render(wrap(<PlanStepLine place={place("paused")} />));
    expect(screen.getByText("Plan paused")).toBeInTheDocument();
  });
});
