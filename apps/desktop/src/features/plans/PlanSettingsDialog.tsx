import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { Field } from "../../components/aaop/Layout";
import { describeError, updatePlanSettings, type PlanDetail } from "../../lib/api";

/** Steps at a time, automatic retries and the reviewer, editable while the plan runs. */
export function PlanSettingsDialog({
  plan,
  open,
  onOpenChange,
}: {
  plan: PlanDetail;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const client = useQueryClient();
  const [maxParallel, setMaxParallel] = useState(plan.maxParallel);
  const [maxAutoRetries, setMaxAutoRetries] = useState(plan.maxAutoRetries);
  const [reviewEnabled, setReviewEnabled] = useState(plan.reviewEnabled);
  const save = useMutation({
    mutationFn: () => updatePlanSettings(plan.id, { maxParallel, maxAutoRetries, reviewEnabled }),
    onSuccess: () => onOpenChange(false),
    onSettled: () => void client.invalidateQueries(),
  });
  const running = plan.status !== "draft" && plan.status !== "drafting";
  // Values set outside this dialog's range (earlier defaults) stay selectable.
  const options = (values: number[], current: number) =>
    [...new Set([...values, current])].sort((a, b) => a - b);
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog" style={{ width: "min(480px, 92vw)" }}>
          <Dialog.Title className="heading m-0">Plan settings</Dialog.Title>
          <Dialog.Description className="small m-0 text-ink-muted">
            {running
              ? "Changes apply from now on: running steps are not stopped, and a step that already used up its retries waits for you (Ask the agent to fix)."
              : "These apply once the plan runs."}
          </Dialog.Description>
          <div className="grid grid-cols-2 gap-3">
            <Field label="Steps running at the same time" htmlFor="settings-parallel">
              <select
                id="settings-parallel"
                className="ao-field"
                value={maxParallel}
                onChange={(e) => setMaxParallel(Number(e.target.value))}
              >
                {options([1, 2, 3, 4], plan.maxParallel).map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Automatic retries per step" htmlFor="settings-retries">
              <select
                id="settings-retries"
                className="ao-field"
                value={maxAutoRetries}
                onChange={(e) => setMaxAutoRetries(Number(e.target.value))}
              >
                {options([0, 1, 2, 3, 4, 5], plan.maxAutoRetries).map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </select>
            </Field>
          </div>
          <label className="flex items-start gap-2">
            <input
              type="checkbox"
              className="mt-1"
              checked={reviewEnabled}
              onChange={(e) => setReviewEnabled(e.target.checked)}
            />
            <span className="flex flex-col">
              <span className="body">Review each step with a reviewer agent</span>
              <span className="small text-ink-faint">
                Turning it off leaves a review already under way to finish; later steps go straight
                to you.
              </span>
            </span>
          </label>
          {save.error ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(save.error)}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button variant="primary" disabled={save.isPending} onClick={() => save.mutate()}>
              {save.isPending ? "Saving…" : "Save"}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
