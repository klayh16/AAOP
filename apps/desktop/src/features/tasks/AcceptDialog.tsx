import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { acceptManually, describeError } from "../../lib/api";

/** Accept without automatic evidence. The note is required and kept on the task (TDS §6.1). */
export function AcceptDialog({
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
  const accept = useMutation({
    meta: { success: "Task accepted" },
    mutationFn: () => acceptManually(taskId, note.trim()),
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
          <Dialog.Title className="heading m-0">Accept without verification</Dialog.Title>
          <Dialog.Description className="small m-0 text-ink-muted">
            No automatic check proves this task done. Say how you checked it; the note is kept with
            the task and it is shown as accepted manually, never as verified.
          </Dialog.Description>
          <label className="label text-ink-muted" htmlFor="accept-note">
            How you checked it (required)
          </label>
          <textarea
            id="accept-note"
            className="ao-field"
            style={{ minHeight: 88, resize: "vertical" }}
            value={note}
            autoFocus
            onChange={(e) => setNote(e.target.value)}
          />
          {accept.isError ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(accept.error)}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button
              variant="primary"
              disabled={!note.trim() || accept.isPending}
              onClick={() => accept.mutate()}
            >
              Accept manually
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
