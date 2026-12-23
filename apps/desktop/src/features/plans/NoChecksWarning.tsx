import { useApp } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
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
        <Button size="sm" onClick={() => navigate({ name: "projects", projectId })}>
          Add checks
        </Button>
      ) : null}
    </div>
  );
}
