import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { useApp } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import { describeError, updatePlanSettings, type PlanDetail } from "../../lib/api";

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="ao-card" aria-label={title} style={{ gap: "var(--space-3)" }}>
      <h3 className="heading m-0">{title}</h3>
      {children}
    </section>
  );
}

function Choice({
  id,
  label,
  help,
  value,
  values,
  onChange,
}: {
  id: string;
  label: string;
  help: string;
  value: number;
  values: number[];
  onChange: (n: number) => void;
}) {
  // A value set outside this range earlier stays selectable.
  const options = [...new Set([...values, value])].sort((a, b) => a - b);
  return (
    <div className="flex items-start justify-between gap-4">
      <label htmlFor={id} className="flex flex-col">
        <span className="body">{label}</span>
        <span className="small text-ink-faint">{help}</span>
      </label>
      <select
        id={id}
        className="ao-field"
        style={{ width: 96, flex: "none" }}
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
      >
        {options.map((n) => (
          <option key={n} value={n}>
            {n}
          </option>
        ))}
      </select>
    </div>
  );
}

function Toggle({
  label,
  help,
  checked,
  onChange,
}: {
  label: string;
  help: ReactNode;
  checked: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <label className="flex items-start gap-2">
      <input
        type="checkbox"
        className="mt-1"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
      />
      <span className="flex flex-col">
        <span className="body">{label}</span>
        <span className="small text-ink-faint">{help}</span>
      </span>
    </label>
  );
}

/** A plan's settings, on their own screen; changes apply from the next reconcile. */
export function PlanSettingsPage({ plan }: { plan: PlanDetail }) {
  const client = useQueryClient();
  const navigate = useApp((s) => s.navigate);
  const back = () => navigate({ name: "plans", planId: plan.id });
  const [maxParallel, setMaxParallel] = useState(plan.maxParallel);
  const [maxAutoRetries, setMaxAutoRetries] = useState(plan.maxAutoRetries);
  const [reviewEnabled, setReviewEnabled] = useState(plan.reviewEnabled);
  const [autoAcceptUnchecked, setAutoAccept] = useState(plan.autoAcceptUnchecked);
  const [autoMerge, setAutoMerge] = useState(plan.autoMerge);
  const [finalReview, setFinalReview] = useState(plan.finalReview);
  const save = useMutation({
    mutationFn: () =>
      updatePlanSettings(plan.id, {
        maxParallel,
        maxAutoRetries,
        reviewEnabled,
        autoAcceptUnchecked,
        autoMerge,
        finalReview,
      }),
    meta: { success: "Plan settings saved" },
    onSuccess: back,
    onSettled: () => void client.invalidateQueries(),
  });
  const running = plan.status !== "draft" && plan.status !== "drafting";
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex flex-none flex-col gap-1 border-b border-line px-6 py-4">
        <div>
          <Button size="sm" variant="ghost" onClick={back}>
            ‹ Back to plan
          </Button>
        </div>
        <h2 className="title m-0">Plan settings</h2>
        <p className="small m-0 text-ink-muted">
          {plan.title}
          {running
            ? " · changes apply from now on; running steps are not stopped."
            : " · these apply once the plan runs."}
        </p>
      </header>
      <div
        className="flex min-h-0 flex-1 flex-col gap-4 overflow-auto p-6"
        style={{ maxWidth: 760 }}
      >
        <Group title="Running">
          <Choice
            id="settings-parallel"
            label="Steps running at the same time"
            help="More starts waiting steps at once. Fewer stops nothing; no new step starts until the count is below it."
            value={maxParallel}
            values={[1, 2, 3, 4]}
            onChange={setMaxParallel}
          />
          <Choice
            id="settings-retries"
            label="Automatic retries per step"
            help="When checks fail, the reviewer asks for changes or a merge conflicts, the step's agent tries again this many times. A step that already used them up waits for you."
            value={maxAutoRetries}
            values={[0, 1, 2, 3, 4, 5]}
            onChange={setMaxAutoRetries}
          />
        </Group>
        <Group title="Review">
          <Toggle
            label="Review each step with a reviewer agent"
            help="A read-only agent reviews each finished step. Turning it off lets a review already under way finish; later steps go straight on."
            checked={reviewEnabled}
            onChange={setReviewEnabled}
          />
        </Group>
        <Group title="Automation">
          <Toggle
            label="Accept steps without checks automatically"
            help={
              reviewEnabled
                ? "When the project has no checks, a step the reviewer approved counts as accepted, and the task says so. Without this, you accept each one."
                : "Needs the reviewer: without checks or a reviewer, nothing has looked at the work, so each step waits for you."
            }
            checked={autoAcceptUnchecked}
            onChange={setAutoAccept}
          />
          <Toggle
            label="Merge automatically"
            help="Ready steps merge into the plan branch, and each milestone is approved and the next one opened, without you. AAOP still stops at a merge conflict, when the plan branch fails its checks, and when the plan is paused."
            checked={autoMerge}
            onChange={setAutoMerge}
          />
          <Toggle
            label="Final review by you"
            help="The last milestone, and the last one after each reopening, always waits for you, even when merging automatically. The plan is done only when you approve it."
            checked={finalReview}
            onChange={setFinalReview}
          />
        </Group>
        {save.error ? (
          <p role="alert" className="small m-0 text-failed">
            {describeError(save.error)}
          </p>
        ) : null}
        <div className="flex gap-2">
          <Button variant="primary" disabled={save.isPending} onClick={() => save.mutate()}>
            {save.isPending ? "Saving…" : "Save"}
          </Button>
          <Button variant="ghost" onClick={back}>
            Cancel
          </Button>
        </div>
      </div>
    </div>
  );
}
