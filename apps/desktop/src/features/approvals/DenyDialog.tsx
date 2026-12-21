import * as Dialog from "@radix-ui/react-dialog";
import { useState } from "react";
import { Button, Kbd } from "../../components/aaop/Controls";

/** Deny with an optional message the agent receives instead of the tool's output. */
export function DenyDialog({
  tool,
  open,
  busy,
  onOpenChange,
  onDeny,
}: {
  tool: string;
  open: boolean;
  busy: boolean;
  onOpenChange: (open: boolean) => void;
  onDeny: (message: string) => void;
}) {
  const [message, setMessage] = useState("");
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(o) => {
        if (!o) setMessage("");
        onOpenChange(o);
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content
          className="ao-dialog"
          onKeyDown={(e) => {
            if (e.metaKey && e.key === "Enter") {
              e.preventDefault();
              onDeny(message);
            }
          }}
        >
          <div className="flex items-center gap-2">
            <Dialog.Title className="heading m-0">Deny {tool}</Dialog.Title>
            <div className="flex-1" />
            <Kbd>Esc</Kbd>
          </div>
          <Dialog.Description className="small m-0 text-ink-muted">
            The agent receives this message instead of the tool&apos;s output and carries on with
            its task.
          </Dialog.Description>
          <label className="label text-ink-muted" htmlFor="deny-msg">
            Message to the agent (optional)
          </label>
          <textarea
            id="deny-msg"
            className="ao-field"
            style={{ minHeight: 88, resize: "vertical" }}
            value={message}
            autoFocus
            onChange={(e) => setMessage(e.target.value)}
          />
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button variant="danger" kbd="⌘↵" disabled={busy} onClick={() => onDeny(message)}>
              Deny
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
