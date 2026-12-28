import { useApp } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import type { PlanStep } from "../../lib/api";
import { usePresets } from "../../lib/queries";

/**
 * Shown when the project has no verification presets: plan steps then finish unverified and
 * wait for the user to accept each one (the checks are the evidence, ADR-022).
 */
export function NoChecksWarning({
  projectId,
  newProject = false,
}: {
  projectId?: string | undefined;
  newProject?: boolean;
}) {
  const navigate = useApp((s) => s.navigate);
  const presets = usePresets(projectId ?? "");
  const missing =
    newProject ||
    (projectId !== undefined && presets.data !== undefined && presets.data.length === 0);
  if (!missing) return null;
  return (
    <div className="ao-banner flex-wrap" role="status" aria-label="No checks">
      <span className="min-w-0 flex-1">
        {newProject
          ? "A new project has no checks yet. Until you add some (tests, type check, lint), steps finish unverified and wait for you to accept each one; the reviewer still looks at them."
          : "This project has no checks (tests, type check, lint). Steps finish unverified and wait for you to accept each one; the reviewer still looks at them."}
      </span>
      {projectId && !newProject ? (
        <Button
          size="sm"
          onClick={() => navigate({ name: "projects", projectId, view: "settings" })}
        >
          Add checks
        </Button>
      ) : null}
    </div>
  );
}

/**
 * After a step that set up end-to-end tests is merged, while no check runs at milestone gates:
 * a reminder to add its command as one (ADR-028). AAOP does not add checks by itself.
 */
export function E2eSuggestion({ projectId, steps }: { projectId: string; steps: PlanStep[] }) {
  const navigate = useApp((s) => s.navigate);
  const presets = usePresets(projectId);
  const setup = steps.find((s) => s.status === "merged" && /end-to-end|e2e/i.test(s.title));
  const list = Array.isArray(presets.data) ? presets.data : null;
  const hasGate = list?.some((p) => p.runAt === "milestone_gate");
  if (!setup || list === null || hasGate) return null;
  return (
    <div className="ao-banner flex-wrap" role="status" aria-label="End-to-end tests">
      <span className="min-w-0 flex-1">
        &ldquo;{setup.title}&rdquo; is merged. Add its test command as a check that runs at
        milestone gates, so every later milestone runs the end-to-end tests on the plan branch.
      </span>
      <Button size="sm" onClick={() => navigate({ name: "projects", projectId, view: "settings" })}>
        Add the check
      </Button>
    </div>
  );
}
