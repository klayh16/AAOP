import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { describeError, reopenPlan, type Plan } from "../../lib/api";

/**
 * Reopen a done plan with the user's feedback (ADR-028): what is missing, and what to add or
 * change. The planning agent proposes the next milestones on the same plan branch.
 */
export function ReopenDialog({
  plan,
  open,
  onOpenChange,
}: {
  plan: Plan;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const client = useQueryClient();
  const id = useId();
  const [feedback, setFeedback] = useState("");
  // Ask first when there are requirements to update (ADR-031).
  const [clarifyFirst, setClarifyFirst] = useState(Boolean(plan.clarify?.requirements));
  const reopen = useMutation({
    mutationFn: () => reopenPlan(plan.id, feedback, clarifyFirst),
    meta: { success: "Plan reopened; the planning agent is planning the next milestones" },
    onSuccess: () => {
      setFeedback("");
      onOpenChange(false);
    },
    onSettled: () => void client.invalidateQueries({ queryKey: ["plans"] }),
  });
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content
          className="ao-dialog ao-reopen-dialog"
          onOpenAutoFocus={(e) => {
            e.preventDefault();
            document.getElementById(id)?.focus();
          }}
        >
          <Dialog.Title className="heading m-0">Reopen with changes</Dialog.Title>
          <Dialog.Description className="body m-0 text-ink-muted">
            Say what is not right yet, and anything to add or change. The planning agent reads the
            plan branch as it is now and proposes one or more new milestones after the finished
            ones. You review them before anything runs.
          </Dialog.Description>
          <label className="label text-ink-muted" htmlFor={id}>
            What is missing, or what to add
          </label>
          <textarea
            id={id}
            className="ao-field"
            rows={7}
            value={feedback}
            placeholder={
              "For example:\n- The OCR misses the date on Điện Máy Xanh invoices.\n- Add export of an asset with its invoices to PDF."
            }
            onChange={(e) => setFeedback(e.target.value)}
          />
          <label className="small flex items-start gap-2">
            <input
              type="checkbox"
              className="mt-0.5"
              checked={clarifyFirst}
              onChange={(e) => setClarifyFirst(e.target.checked)}
            />
            <span className="flex flex-col">
              <span>Ask me questions first</span>
              <span className="text-ink-muted">
                An interviewer asks about what your note leaves unclear and updates REQUIREMENTS.md;
                then the planning agent proposes the milestones.
              </span>
            </span>
          </label>
          {reopen.error ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(reopen.error)}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button
              variant="primary"
              disabled={!feedback.trim() || reopen.isPending}
              onClick={() => reopen.mutate()}
            >
              {reopen.isPending ? "Reopening…" : "Reopen and plan"}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
