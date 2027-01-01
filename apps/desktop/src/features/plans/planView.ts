/** Whether a plan shows its steps as a list or a graph, remembered per plan. */
const VIEW_KEY = (planId: string) => `aaop.plan-view.${planId}`;
export type PlanView = "list" | "graph";

export function loadPlanView(planId: string): PlanView {
  try {
    return localStorage.getItem(VIEW_KEY(planId)) === "graph" ? "graph" : "list";
  } catch {
    return "list";
  }
}
export function savePlanView(planId: string, view: PlanView): void {
  try {
    localStorage.setItem(VIEW_KEY(planId), view);
  } catch {
    // Storage can be unavailable; the choice is then not remembered.
  }
}
