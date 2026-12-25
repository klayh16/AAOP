import { useApp } from "../../app/store";
import { ReviewPanel } from "./PlanDetail";
import type { PlanDetail, PlanStep } from "../../lib/api";
import { usePlans } from "../../lib/queries";

export interface StepPlace {
  plan: PlanDetail;
  step: PlanStep;
  milestone: number;
  milestones: number;
  index: number;
  count: number;
}

/** Where a task sits in a plan, if it is a plan step (ADR-022). */
export function placeOf(plans: PlanDetail[], taskId: string): StepPlace | null {
  for (const plan of plans) {
    const step = plan.steps.find((s) => s.taskId === taskId);
    if (!step) continue;
    const milestone = plan.milestones.findIndex((m) => m.id === step.milestoneId);
    const siblings = plan.steps.filter((s) => s.milestoneId === step.milestoneId);
    return {
      plan,
      step,
      milestone: milestone + 1,
      milestones: plan.milestones.length,
      index: siblings.findIndex((s) => s.id === step.id) + 1,
      count: siblings.length,
    };
  }
  return null;
}

/** Why the plan is not finishing this step's turn for the user, if it is not. */
export type StepHold = "paused-ours" | "paused-yours" | "milestone" | "taken-over";

/**
 * The orchestrator presses Finish only for turns it started, and only while the plan is active
 * (`sync_step`). `primarySessionId` is the task's primary session.
 */
export function stepHold(place: StepPlace, primarySessionId: string | null): StepHold | null {
  const ours =
    primarySessionId !== null &&
    place.step.orchestratedSessionId !== null &&
    primarySessionId === place.step.orchestratedSessionId;
  switch (place.plan.status) {
    case "paused":
      return ours ? "paused-ours" : "paused-yours";
    case "milestone_review":
      return "milestone";
    case "active":
      return place.step.status === "with_you" && !ours ? "taken-over" : null;
    default:
      return null;
  }
}

export function useStepPlace(taskId: string): StepPlace | null {
  const plans = usePlans();
  return placeOf(plans.data ?? [], taskId);
}

/** "Plan X · milestone 2/3 · step 1/4", linking to the plan. */
export function PlanStepLine({ place }: { place: StepPlace }) {
  const navigate = useApp((s) => s.navigate);
  return (
    <div className="small flex flex-wrap items-center gap-1 text-ink-muted">
      <button
        type="button"
        className="ao-link"
        onClick={() => navigate({ name: "plans", planId: place.plan.id })}
      >
        Plan {place.plan.title}
      </button>
      <span>
        · milestone {place.milestone}/{place.milestones} · step {place.index}/{place.count}
      </span>
      {place.plan.status === "paused" ? <span className="ao-chip">Plan paused</span> : null}
      {place.plan.status === "milestone_review" ? (
        <span className="ao-chip">Milestone review</span>
      ) : null}
      {place.step.status === "pending" ? <span>· starts when the plan reaches it</span> : null}
      {place.step.autoRetriesUsed > 0 ? (
        <span>
          · automatic retry {place.step.autoRetriesUsed}/{place.plan.maxAutoRetries}
        </span>
      ) : null}
      {place.step.review ? (
        <div className="mt-1 w-full">
          <ReviewPanel review={place.step.review} />
        </div>
      ) : null}
    </div>
  );
}
