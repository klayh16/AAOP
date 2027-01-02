import type { PlanDetail, PlanStep } from "../../lib/api";
import { statusInfo } from "../../lib/status";

/** Size of a step card in the graph. */
export const STEP_W = 248;
export const STEP_H = 78;
/** Room for a milestone's header above its steps. */
export const HEAD = 64;
const PAD = 16;

export interface GraphStep {
  id: string;
  step: PlanStep;
  x: number;
  y: number;
}
export interface GraphColumn {
  id: string;
  name: string;
  index: number;
  /** Approved in an earlier round: shown faded. */
  faded: boolean;
  merged: number;
  total: number;
  x: number;
  y: number;
  width: number;
  height: number;
}
export interface GraphEdge {
  id: string;
  source: string;
  target: string;
  /** Implied by a longer chain; drawn only when one of its ends is in focus. */
  redundant: boolean;
  /** To the next column, straight down to the next step, or around the side of the column. */
  route?: "across" | "down" | "side";
}
export interface PlanGraphLayout {
  columns: GraphColumn[];
  steps: GraphStep[];
  edges: GraphEdge[];
}

const edgeId = (from: string, to: string) => `${from}->${to}`;

/** Every dependency edge, marked redundant when a longer chain already implies it. */
export function dependencyEdges(plan: PlanDetail): GraphEdge[] {
  const byKey = new Map(plan.steps.map((s) => [s.key, s]));
  const depsOf = (s: PlanStep) =>
    s.dependsOn.map((k) => byKey.get(k)).filter((d): d is PlanStep => Boolean(d) && d !== s);
  // Ancestors of each step, memoised; a cycle (a plan with problems) is cut, not followed.
  const memo = new Map<string, Set<string>>();
  const visiting = new Set<string>();
  const ancestors = (s: PlanStep): Set<string> => {
    const known = memo.get(s.id);
    if (known) return known;
    const out = new Set<string>();
    if (visiting.has(s.id)) return out;
    visiting.add(s.id);
    for (const d of depsOf(s)) {
      out.add(d.id);
      for (const a of ancestors(d)) out.add(a);
    }
    visiting.delete(s.id);
    memo.set(s.id, out);
    return out;
  };
  const edges: GraphEdge[] = [];
  for (const s of plan.steps) {
    const deps = depsOf(s);
    for (const d of deps) {
      const redundant = deps.some((other) => other !== d && ancestors(other).has(d.id));
      edges.push({ id: edgeId(d.id, s.id), source: d.id, target: s.id, redundant });
    }
  }
  return edges;
}

const COL_GAP = 88;
const ROW_GAP = 14;

/**
 * Lays a plan out for the graph view: each milestone is a column, its steps stacked so that a
 * step comes below the steps it depends on in the same column; ties go to the order that keeps
 * lines from earlier columns short. Pure, so it is tested without a browser.
 */
export function layoutPlan(plan: PlanDetail, options: { footer?: number } = {}): PlanGraphLayout {
  const edges = dependencyEdges(plan);
  const direct = edges.filter((e) => !e.redundant);
  const byId = new Map(plan.steps.map((s) => [s.id, s]));
  const row = new Map<string, number>();
  const steps: GraphStep[] = [];
  let rows = 1;
  plan.milestones.forEach((m, c) => {
    const own = plan.steps
      .filter((s) => s.milestoneId === m.id)
      .sort((a, b) => a.position - b.position);
    const ownIds = new Set(own.map((s) => s.id));
    const inside = direct.filter((e) => ownIds.has(e.source) && ownIds.has(e.target));
    const waiting = new Map(own.map((s) => [s.id, inside.filter((e) => e.target === s.id).length]));
    const pull = (s: PlanStep) => {
      const from = direct
        .filter((e) => e.target === s.id && row.has(e.source))
        .map((e) => row.get(e.source) ?? 0);
      return from.length ? from.reduce((a, b) => a + b, 0) / from.length : s.position;
    };
    const placed: PlanStep[] = [];
    while (placed.length < own.length) {
      const free = own.filter((s) => !placed.includes(s) && (waiting.get(s.id) ?? 0) === 0);
      // A cycle (a plan with problems) must not stall the layout.
      const pool = free.length ? free : own.filter((s) => !placed.includes(s));
      const next = [...pool].sort((a, b) => pull(a) - pull(b) || a.position - b.position)[0];
      if (!next) break;
      placed.push(next);
      row.set(next.id, placed.length - 1);
      for (const e of inside.filter((e) => e.source === next.id))
        waiting.set(e.target, (waiting.get(e.target) ?? 1) - 1);
    }
    placed.forEach((s, r) =>
      steps.push({
        id: s.id,
        step: s,
        x: PAD + c * (STEP_W + PAD * 2 + COL_GAP),
        y: HEAD + PAD + r * (STEP_H + ROW_GAP),
      }),
    );
    rows = Math.max(rows, placed.length);
  });
  // Room under the steps for a column's own controls (the editor's "+ Add step").
  const height = HEAD + PAD * 2 + rows * (STEP_H + ROW_GAP) - ROW_GAP + (options.footer ?? 0);
  const columns: GraphColumn[] = plan.milestones.map((m, index) => {
    const own = steps.filter((g) => g.step.milestoneId === m.id);
    return {
      id: m.id,
      name: m.name,
      index,
      faded: Boolean(m.approvedAt) && plan.round > 0,
      merged: own.filter((g) => g.step.status === "merged").length,
      total: own.length,
      x: index * (STEP_W + PAD * 2 + COL_GAP),
      y: 0,
      width: STEP_W + PAD * 2,
      height,
    };
  });
  const colOf = (id: string) => byId.get(id)?.milestoneId;
  return {
    columns,
    steps,
    edges: edges.map((e) => {
      const same = colOf(e.source) === colOf(e.target);
      const gap = Math.abs((row.get(e.target) ?? 0) - (row.get(e.source) ?? 0));
      return { ...e, route: same ? (gap === 1 ? "down" : "side") : "across" };
    }),
  };
}

const FINISHED = new Set(["merged", "skipped", "cancelled"]);

/** Steps that can start now: not started, and everything they depend on is merged or skipped. */
export function readySteps(plan: PlanDetail): Set<string> {
  const byKey = new Map(plan.steps.map((s) => [s.key, s]));
  return new Set(
    plan.steps
      .filter((s) => s.status === "pending")
      .filter((s) =>
        s.dependsOn.every((k) => {
          const d = byKey.get(k);
          return !d || d.status === "merged" || d.status === "skipped";
        }),
      )
      .map((s) => s.id),
  );
}

/**
 * The longest chain of unfinished steps, first to last: it decides when the plan can finish.
 * Each step counts one, as AAOP has no durations yet.
 */
export function criticalPath(plan: PlanDetail): { ids: string[]; edges: Set<string> } {
  const byKey = new Map(plan.steps.map((s) => [s.key, s]));
  const open = plan.steps.filter((s) => !FINISHED.has(s.status));
  const memo = new Map<string, { len: number; prev: PlanStep | null }>();
  const visiting = new Set<string>();
  const best = (s: PlanStep): { len: number; prev: PlanStep | null } => {
    const known = memo.get(s.id);
    if (known) return known;
    if (visiting.has(s.id)) return { len: 0, prev: null };
    visiting.add(s.id);
    let out = { len: 1, prev: null as PlanStep | null };
    for (const k of s.dependsOn) {
      const d = byKey.get(k);
      if (!d || FINISHED.has(d.status)) continue;
      const r = best(d);
      if (r.len + 1 > out.len) out = { len: r.len + 1, prev: d };
    }
    visiting.delete(s.id);
    memo.set(s.id, out);
    return out;
  };
  let end: PlanStep | null = null;
  for (const s of open) if (!end || best(s).len > best(end).len) end = s;
  const ids: string[] = [];
  const edges = new Set<string>();
  for (let cur = end; cur;) {
    ids.unshift(cur.id);
    const prev: PlanStep | null = best(cur).prev;
    if (prev) edges.add(edgeId(prev.id, cur.id));
    cur = prev;
  }
  return { ids, edges };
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
