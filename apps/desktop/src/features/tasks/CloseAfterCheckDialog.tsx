import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { describeError, markFailedAfterCheck } from "../../lib/api";

/** Closes a running task whose session ended without a confirmed outcome (TDS §12.1). */
export function CloseAfterCheckDialog({
  taskId,
  open,
  onOpenChange,
}: {
  taskId: string;
  open: boolean;
  onOpenChange: (o: boolean) => void;
}) {
  const client = useQueryClient();
  const [note, setNote] = useState("");
  const close = useMutation({
    meta: { success: "Task closed" },
    mutationFn: () => markFailedAfterCheck(taskId, note.trim()),
    onSuccess: () => {
      setNote("");
      onOpenChange(false);
    },
    onSettled: () => void client.invalidateQueries(),
  });
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog">
          <Dialog.Title className="heading m-0">Mark failed after checking</Dialog.Title>
          <Dialog.Description className="small m-0 text-ink-muted">
            AAOP could not confirm how the run ended, so it will not guess. If you checked the
            worktree and the log and the work did not finish, close the task as failed. You can then
            launch it again.
          </Dialog.Description>
          <label className="label text-ink-muted" htmlFor="check-note">
            What you checked (required)
          </label>
          <textarea
            id="check-note"
            className="ao-field"
            style={{ minHeight: 80, resize: "vertical" }}
            value={note}
            autoFocus
            onChange={(e) => setNote(e.target.value)}
          />
          {close.isError ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(close.error)}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button
              variant="danger"
              disabled={!note.trim() || close.isPending}
              onClick={() => close.mutate()}
            >
              Mark failed
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
