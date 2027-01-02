import type { PlanOutline, StepOutline } from "../../lib/api";

/**
 * Edits of a draft plan's outline made on the graph (ADR-032). Each returns the new outline, or
 * the reason it is refused; a refused edit changes nothing. Structural rules match the backend's
 * `PlanOutline::problems`: no cycles, no dependency on a later milestone, no unknown keys.
 * Warnings are advice: the edit is made, and the user can undo it.
 */
export type EditResult =
  | { ok: true; outline: PlanOutline; warning?: string | undefined; info: string }
  | { ok: false; error: string };

/** Milestones the user may not change: done in earlier rounds (ADR-028), by index. */
export type Locked = ReadonlySet<number>;

interface Where {
  m: number;
  i: number;
  step: StepOutline;
}

function find(outline: PlanOutline, key: string): Where | null {
  for (const [m, milestone] of outline.milestones.entries()) {
    const i = milestone.steps.findIndex((s) => s.key === key);
    const step = milestone.steps[i];
    if (step) return { m, i, step };
  }
  return null;
}

function clone(outline: PlanOutline): PlanOutline {
  return {
    milestones: outline.milestones.map((m) => ({
      ...m,
      steps: m.steps.map((s) => ({ ...s, dependsOn: [...s.dependsOn] })),
    })),
  };
}

function update(outline: PlanOutline, key: string, f: (s: StepOutline) => StepOutline) {
  return {
    milestones: outline.milestones.map((m) => ({
      ...m,
      steps: m.steps.map((s) => (s.key === key ? f(s) : s)),
    })),
  };
}

/** Whether `to` can already reach `from` through dependencies (so from → to closes a loop). */
function reaches(outline: PlanOutline, start: string, goal: string): boolean {
  const seen = new Set<string>();
  const stack = [start];
  while (stack.length) {
    const key = stack.pop() as string;
    if (key === goal) return true;
    if (seen.has(key)) continue;
    seen.add(key);
    stack.push(...(find(outline, key)?.step.dependsOn ?? []));
  }
  return false;
}

const LOCKED = "Milestones done in earlier rounds are locked.";

/** `to` starts only after `from` is merged. */
export function connect(
  outline: PlanOutline,
  from: string,
  to: string,
  locked: Locked = new Set(),
): EditResult {
  const a = find(outline, from);
  const b = find(outline, to);
  if (!a || !b) return { ok: false, error: "That step is no longer in the plan." };
  if (from === to) return { ok: false, error: "A step cannot wait for itself." };
  if (locked.has(b.m)) return { ok: false, error: LOCKED };
  if (b.step.dependsOn.includes(from))
    return { ok: false, error: `${to} already waits for ${from}.` };
  if (a.m > b.m)
    return {
      ok: false,
      error: `${to} is in milestone ${b.m + 1} and cannot wait for ${from} in milestone ${a.m + 1}: that milestone runs later.`,
    };
  if (reaches(outline, from, to))
    return {
      ok: false,
      error: `${from} already waits for ${to}, directly or through other steps; this would make them wait for each other.`,
    };
  return {
    ok: true,
    outline: update(outline, to, (s) => ({ ...s, dependsOn: [...s.dependsOn, from] })),
    info: `${to} now waits for ${from}.`,
  };
}

const STOP = new Set([
  "with",
  "from",
  "that",
  "this",
  "into",
  "their",
  "each",
  "when",
  "then",
  "than",
  "have",
  "step",
  "steps",
  "the",
  "and",
  "for",
  "các",
  "của",
  "cho",
  "một",
  "những",
  "được",
  "trong",
  "với",
  "và",
  "khi",
  "này",
  "để",
  "theo",
]);

function words(text: string): Set<string> {
  return new Set(
    text
      .toLowerCase()
      .normalize("NFC")
      .split(/[^\p{L}\p{N}]+/u)
      .filter((w) => w.length >= 4 && !STOP.has(w))
      // A rough stem, so "sign" and "signed", "export" and "exports" meet.
      .map((w) => w.slice(0, 4)),
  );
}

/**
 * Why removing `from` from `to`'s dependencies may be a mistake, if it looks like one: `to`
 * mentions `from`, or they share several words, so `to` may need `from`'s work.
 */
export function removalWarning(outline: PlanOutline, from: string, to: string): string | undefined {
  const a = find(outline, from)?.step;
  const b = find(outline, to)?.step;
  if (!a || !b) return undefined;
  const text = [b.title, b.objective, ...b.constraints, ...b.sections].join(" ");
  // The whole key, not a piece of a word: "a" must not match every "a".
  const escaped = from.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  if (
    from.length >= 3 &&
    new RegExp(`(^|[^\\p{L}\\p{N}_-])${escaped}($|[^\\p{L}\\p{N}_-])`, "iu").test(text)
  )
    return `${to} mentions ${from} in its description; it may need that work first.`;
  const mine = words(`${b.title} ${b.objective}`);
  const theirs = `${a.title} ${a.objective}`;
  const shared = [...words(theirs)].filter((w) => mine.has(w));
  if (shared.length >= 1) {
    // Quote the words as the other step wrote them.
    const quoted = shared.map(
      (stem) =>
        theirs.split(/[^\p{L}\p{N}]+/u).find((w) => w.toLowerCase().startsWith(stem)) ?? stem,
    );
    return `${to} and ${from} both talk about “${quoted.slice(0, 3).join("”, “")}”; ${to} may need ${from}'s work first.`;
  }
  return undefined;
}

/** `to` no longer waits for `from`. */
export function disconnect(
  outline: PlanOutline,
  from: string,
  to: string,
  locked: Locked = new Set(),
): EditResult {
  const b = find(outline, to);
  if (!b || !b.step.dependsOn.includes(from))
    return { ok: false, error: `${to} does not wait for ${from}.` };
  if (locked.has(b.m)) return { ok: false, error: LOCKED };
  const next = update(outline, to, (s) => ({
    ...s,
    dependsOn: s.dependsOn.filter((k) => k !== from),
  }));
  let warning = removalWarning(outline, from, to);
  const left = find(next, to)?.step.dependsOn.length ?? 0;
  if (!warning && left === 0 && b.m > 0)
    warning = `${to} now waits for nothing: it starts as soon as milestone ${b.m + 1} starts.`;
  return { ok: true, outline: next, warning, info: `${to} no longer waits for ${from}.` };
}

/** Moves a step to the end of another milestone. */
export function moveStep(
  outline: PlanOutline,
  key: string,
  target: number,
  locked: Locked = new Set(),
): EditResult {
  const at = find(outline, key);
  if (!at) return { ok: false, error: "That step is no longer in the plan." };
  if (at.m === target) return { ok: false, error: `${key} is already in that milestone.` };
  if (locked.has(at.m) || locked.has(target)) return { ok: false, error: LOCKED };
  const late = at.step.dependsOn.filter((k) => (find(outline, k)?.m ?? 0) > target);
  if (late.length)
    return {
      ok: false,
      error: `${key} waits for ${late.join(", ")}, which run${late.length > 1 ? "" : "s"} after milestone ${target + 1}. Remove that dependency first, or move it further.`,
    };
  const early = outline.milestones
    .flatMap((m, mi) => m.steps.map((s) => ({ s, mi })))
    .filter(({ s, mi }) => s.dependsOn.includes(key) && mi < target)
    .map(({ s }) => s.key);
  if (early.length)
    return {
      ok: false,
      error: `${early.join(", ")} wait${early.length > 1 ? "" : "s"} for ${key} in an earlier milestone; moving ${key} to milestone ${target + 1} would hold ${early.length > 1 ? "them" : "it"} back forever.`,
    };
  const next = clone(outline);
  const [step] = next.milestones[at.m]?.steps.splice(at.i, 1) ?? [];
  if (!step) return { ok: false, error: "That step is no longer in the plan." };
  next.milestones[target]?.steps.push(step);
  return {
    ok: true,
    outline: next,
    info: `${key} moved to milestone ${target + 1} (${next.milestones[target]?.name ?? ""}).`,
  };
}

/** Adds a step at the end of a milestone. */
export function addStep(
  outline: PlanOutline,
  target: number,
  step: Pick<StepOutline, "key" | "title" | "objective">,
  locked: Locked = new Set(),
): EditResult {
  if (locked.has(target)) return { ok: false, error: LOCKED };
  if (!step.title.trim() || !step.objective.trim())
    return { ok: false, error: "A step needs a title and what it should do." };
  if (find(outline, step.key)) return { ok: false, error: `${step.key} is already used.` };
  const next = clone(outline);
  next.milestones[target]?.steps.push({
    key: step.key,
    title: step.title.trim(),
    objective: step.objective.trim(),
    sections: [],
    constraints: [],
    acceptanceCriteria: [],
    dependsOn: [],
  });
  return { ok: true, outline: next, info: `${step.key} added to milestone ${target + 1}.` };
}

/** Removes a step; steps that waited for it stop waiting for it. */
export function removeStep(
  outline: PlanOutline,
  key: string,
  locked: Locked = new Set(),
): EditResult {
  const at = find(outline, key);
  if (!at) return { ok: false, error: "That step is no longer in the plan." };
  if (locked.has(at.m)) return { ok: false, error: LOCKED };
  const waiting = outline.milestones
    .flatMap((m) => m.steps)
    .filter((s) => s.dependsOn.includes(key))
    .map((s) => s.key);
  const next = clone(outline);
  next.milestones[at.m]?.steps.splice(at.i, 1);
  for (const m of next.milestones)
    for (const s of m.steps) s.dependsOn = s.dependsOn.filter((k) => k !== key);
  return {
    ok: true,
    outline: next,
    info: `${key} removed.`,
    warning: waiting.length
      ? `${waiting.join(", ")} waited for ${key} and no longer wait${waiting.length > 1 ? "" : "s"} for anything in its place.`
      : undefined,
  };
}

/** Steps `to` could wait for without breaking a rule, for the "add a dependency" menu. */
export function candidates(outline: PlanOutline, to: string, locked: Locked = new Set()): string[] {
  return outline.milestones
    .flatMap((m) => m.steps.map((s) => s.key))
    .filter((k) => connect(outline, k, to, locked).ok);
}
