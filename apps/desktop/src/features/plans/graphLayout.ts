import dagre from "@dagrejs/dagre";
import type { PlanDetail, PlanStep } from "../../lib/api";
import { statusInfo } from "../../lib/status";

/** Size of a step box in the graph. */
export const STEP_W = 232;
export const STEP_H = 64;
const PAD = 20;
const HEAD = 40;
const GAP = 28;

export interface GraphStepNode {
  id: string;
  kind: "step";
  milestoneId: string;
  step: PlanStep;
  /** Relative to its milestone. */
  x: number;
  y: number;
}
export interface GraphMilestoneNode {
  id: string;
  kind: "milestone";
  name: string;
  index: number;
  /** Approved in an earlier round: shown faded. */
  faded: boolean;
  x: number;
  y: number;
  width: number;
  height: number;
}
export interface GraphEdge {
  id: string;
  /** Step ids. */
  source: string;
  target: string;
  /** The dependency crosses milestones. */
  crossing: boolean;
}
export interface PlanGraphLayout {
  milestones: GraphMilestoneNode[];
  steps: GraphStepNode[];
  edges: GraphEdge[];
}

/**
 * Lays a plan out for the graph view: each milestone is a box whose steps are placed left to
 * right by their dependencies; milestones are stacked in order. Pure, so it is tested without a
 * browser.
 */
export function layoutPlan(plan: PlanDetail): PlanGraphLayout {
  const byKey = new Map(plan.steps.map((s) => [s.key, s]));
  const milestones: GraphMilestoneNode[] = [];
  const steps: GraphStepNode[] = [];
  let top = 0;
  plan.milestones.forEach((m, index) => {
    const own = plan.steps
      .filter((s) => s.milestoneId === m.id)
      .sort((a, b) => a.position - b.position);
    const g = new dagre.graphlib.Graph();
    g.setGraph({ rankdir: "LR", nodesep: 18, ranksep: 56, marginx: 0, marginy: 0 });
    g.setDefaultEdgeLabel(() => ({}));
    for (const s of own) g.setNode(s.id, { width: STEP_W, height: STEP_H });
    for (const s of own)
      for (const dep of s.dependsOn) {
        const from = byKey.get(dep);
        if (from && from.milestoneId === m.id) g.setEdge(from.id, s.id);
      }
    let width = STEP_W;
    let height = STEP_H;
    if (own.length > 0) {
      dagre.layout(g);
      let maxX = 0;
      let maxY = 0;
      for (const s of own) {
        const n = g.node(s.id);
        const x = n.x - STEP_W / 2;
        const y = n.y - STEP_H / 2;
        maxX = Math.max(maxX, x + STEP_W);
        maxY = Math.max(maxY, y + STEP_H);
        steps.push({ id: s.id, kind: "step", milestoneId: m.id, step: s, x: PAD + x, y: HEAD + y });
      }
      width = maxX;
      height = maxY;
    }
    const box = {
      id: m.id,
      kind: "milestone" as const,
      name: m.name,
      index,
      faded: Boolean(m.approvedAt) && plan.round > 0,
      x: 0,
      y: top,
      width: width + PAD * 2,
      height: HEAD + height + PAD,
    };
    milestones.push(box);
    top += box.height + GAP;
  });
  const edges: GraphEdge[] = [];
  for (const s of plan.steps)
    for (const dep of s.dependsOn) {
      const from = byKey.get(dep);
      if (!from) continue;
      edges.push({
        id: `${from.id}->${s.id}`,
        source: from.id,
        target: s.id,
        crossing: from.milestoneId !== s.milestoneId,
      });
    }
  return { milestones, steps, edges };
}

const DONE = new Set(["merged", "skipped"]);

/** How a waiting step is described, in words a user reads. */
function stateOf(step: PlanStep): string {
  if (step.status === "running" && step.autoRetriesUsed > 0)
    return `is retrying (${step.autoRetriesUsed})`;
  const phrase: Partial<Record<PlanStep["status"], string>> = {
    pending: "has not started",
    running: "is running",
    with_you: "waits for your reply",
    reviewing: "is in review",
    awaiting_merge: "is ready to merge",
    conflict: "has a merge conflict",
    needs_you: "needs you",
    merged: "is merged",
    skipped: "was skipped",
    cancelled: "was cancelled",
  };
  return phrase[step.status] ?? `is ${statusInfo(step.status).label.toLowerCase()}`;
}

export interface Blockers {
  /** Step ids on the path that holds this step back, including transitive ones. */
  ids: Set<string>;
  /** Edge ids along that path. */
  edges: Set<string>;
  /** One line that says what the step waits for. */
  reason: string | null;
}

/** What a step waits for: its unfinished dependencies, followed back through theirs. */
export function blockers(plan: PlanDetail, stepId: string): Blockers {
  const byKey = new Map(plan.steps.map((s) => [s.key, s]));
  const step = plan.steps.find((s) => s.id === stepId);
  const ids = new Set<string>();
  const edges = new Set<string>();
  if (!step) return { ids, edges, reason: null };
  const direct = step.dependsOn
    .map((k) => byKey.get(k))
    .filter((s): s is PlanStep => Boolean(s) && !DONE.has(s?.status ?? ""));
  const queue = [step];
  while (queue.length > 0) {
    const cur = queue.shift() as PlanStep;
    for (const k of cur.dependsOn) {
      const dep = byKey.get(k);
      if (!dep || DONE.has(dep.status)) continue;
      edges.add(`${dep.id}->${cur.id}`);
      if (!ids.has(dep.id)) {
        ids.add(dep.id);
        queue.push(dep);
      }
    }
  }
  let reason: string;
  if (DONE.has(step.status)) reason = `${step.key} ${stateOf(step)}.`;
  else if (direct.length === 0)
    reason = `${step.key} waits for no other step and ${stateOf(step)}.`;
  else {
    const parts = direct.slice(0, 3).map((d) => `${d.key}, which ${stateOf(d)}`);
    const more = direct.length > 3 ? ` and ${direct.length - 3} more` : "";
    reason = `${step.key} waits for ${parts.join("; ")}${more}.`;
  }
  return { ids, edges, reason };
}
