import { describe, expect, it } from "vitest";
import type { PlanOutline, StepOutline } from "../../lib/api";
import {
  addStep,
  candidates,
  connect,
  disconnect,
  moveStep,
  removalWarning,
  removeStep,
} from "./outlineEdit";

const s = (
  key: string,
  title: string,
  dependsOn: string[] = [],
  objective = title,
): StepOutline => ({
  key,
  title,
  objective,
  sections: [],
  constraints: [],
  acceptanceCriteria: [],
  dependsOn,
});

const outline = (): PlanOutline => ({
  milestones: [
    {
      name: "M1 Core",
      steps: [
        s("m1-scaffold", "Project skeleton"),
        s("m1-auth", "Sign up, sign in and sign out", ["m1-scaffold"]),
        s(
          "m1-delete",
          "Delete the account after sign in",
          ["m1-auth"],
          "Let a signed-in user delete the account",
        ),
      ],
    },
    {
      name: "M2 Tracking",
      steps: [
        s("m2-shoes", "Manage shoes", ["m1-scaffold"]),
        s("m2-usage", "Log runs", ["m2-shoes"]),
      ],
    },
  ],
});

const keys = (o: PlanOutline, m: number) => o.milestones[m]?.steps.map((x) => x.key);
const deps = (o: PlanOutline, key: string) =>
  o.milestones.flatMap((m) => m.steps).find((x) => x.key === key)?.dependsOn;

describe("editing a draft plan on the graph", () => {
  it("connects steps and refuses loops, later milestones and duplicates", () => {
    const o = outline();
    const ok = connect(o, "m1-auth", "m2-usage");
    expect(ok.ok && deps(ok.outline, "m2-usage")).toEqual(["m2-shoes", "m1-auth"]);
    expect(deps(o, "m2-usage")).toEqual(["m2-shoes"]);
    const loop = connect(o, "m1-delete", "m1-scaffold");
    expect(loop.ok ? "" : loop.error).toMatch(/wait for each other/);
    const later = connect(o, "m2-shoes", "m1-delete");
    expect(later.ok ? "" : later.error).toMatch(
      /milestone 1 .* milestone 2: that milestone runs later/,
    );
    expect(connect(o, "m1-auth", "m1-delete").ok).toBe(false);
    expect(connect(o, "m1-auth", "m1-auth").ok).toBe(false);
  });

  it("warns when a removed dependency looks needed", () => {
    const o = outline();
    const r = disconnect(o, "m1-auth", "m1-delete");
    expect(r.ok).toBe(true);
    expect(r.ok && r.warning).toMatch(/both talk about/);
    expect(r.ok && deps(r.outline, "m1-delete")).toEqual([]);
    expect(removalWarning(o, "m1-scaffold", "m2-shoes")).toBeUndefined();
    // A step that now waits for nothing in a later milestone is worth saying too.
    const alone = disconnect(o, "m1-scaffold", "m2-shoes");
    expect(alone.ok && alone.warning).toMatch(/starts as soon as milestone 2 starts/);
    const mentions = {
      milestones: [
        {
          name: "M",
          steps: [
            s("m1-db", "Storage"),
            s("m1-csv", "Export", ["m1-db"], "Export what m1-db saved"),
          ],
        },
      ],
    };
    expect(removalWarning(mentions, "m1-db", "m1-csv")).toMatch(/mentions m1-db/);
  });

  it("moves a step only where its dependencies still come first", () => {
    const o = outline();
    const down = moveStep(o, "m1-delete", 1);
    expect(down.ok && keys(down.outline, 1)).toEqual(["m2-shoes", "m2-usage", "m1-delete"]);
    const up = moveStep(o, "m2-usage", 0);
    expect(up.ok ? "" : up.error).toMatch(/waits for m2-shoes, which runs after milestone 1/);
    const holds = moveStep(o, "m1-scaffold", 1);
    expect(holds.ok ? "" : holds.error).toMatch(
      /m1-auth wait.* for m1-scaffold in an earlier milestone/,
    );
  });

  it("adds and removes steps; steps that waited for a removed one are told", () => {
    const o = outline();
    const added = addStep(o, 1, { key: "m2-3", title: "Export", objective: "Export runs to CSV" });
    expect(added.ok && keys(added.outline, 1)).toEqual(["m2-shoes", "m2-usage", "m2-3"]);
    expect(addStep(o, 1, { key: "m2-3", title: " ", objective: "x" }).ok).toBe(false);
    expect(addStep(o, 1, { key: "m1-auth", title: "x", objective: "x" }).ok).toBe(false);
    const gone = removeStep(o, "m1-auth");
    expect(gone.ok && deps(gone.outline, "m1-delete")).toEqual([]);
    expect(gone.ok && gone.warning).toMatch(/m1-delete waited for m1-auth/);
  });

  it("leaves milestones done in earlier rounds alone", () => {
    const o = outline();
    const locked = new Set([0]);
    expect(connect(o, "m1-scaffold", "m1-delete", locked).ok).toBe(false);
    expect(connect(o, "m1-auth", "m2-usage", locked).ok).toBe(true);
    expect(moveStep(o, "m1-delete", 1, locked).ok).toBe(false);
    expect(removeStep(o, "m1-auth", locked).ok).toBe(false);
    expect(disconnect(o, "m1-scaffold", "m2-shoes", locked).ok).toBe(true);
  });

  it("offers only dependencies that keep the plan valid", () => {
    expect(candidates(outline(), "m1-auth")).toEqual(["m1-delete"].filter(() => false));
    expect(candidates(outline(), "m2-usage").sort()).toEqual([
      "m1-auth",
      "m1-delete",
      "m1-scaffold",
    ]);
  });
});
