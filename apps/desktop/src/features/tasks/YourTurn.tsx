import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { describeError, finishTask, followUp, type TaskListItem } from "../../lib/api";
import { providerName } from "../../lib/providers";
import { usePresets, useProviders, useSessionEvents } from "../../lib/queries";

/**
 * The agent finished its turn (ADR-021): send what it should do next, or finish the task, which
 * runs the project's checks.
 */
export function YourTurn({ task }: { task: TaskListItem }) {
  const client = useQueryClient();
  const [message, setMessage] = useState("");
  const events = useSessionEvents(task.primarySession?.id ?? "");
  const presets = usePresets(task.projectId ?? "");
  const providers = useProviders();
  const lastReply = [...(events.data ?? [])]
    .reverse()
    .find((e) => e.eventType === "assistant.message");
  const canResume = Boolean(
    providers.data?.some(
      (p) =>
        p.provider === task.provider &&
        p.availability === "available" &&
        p.capabilities.capabilities.resume_session === "supported",
    ),
  );
  const hasChecks = (presets.data?.length ?? 0) > 0;
  const send = useMutation({
    meta: { success: "Sent to the agent" },
    mutationFn: () => followUp(task.id, message.trim()),
    onSuccess: () => setMessage(""),
    onSettled: () => void client.invalidateQueries(),
  });
  const finish = useMutation({
    meta: { success: "Task finished" },
    mutationFn: () => finishTask(task.id),
    onSettled: () => void client.invalidateQueries(),
  });
  const busy = send.isPending || finish.isPending;
  const error = send.error ?? finish.error;
  return (
    <section className="ao-card" aria-label="Your turn" style={{ gap: "var(--space-2)" }}>
      <div className="flex items-baseline gap-2">
        <h3 className="heading m-0">Your turn</h3>
        <span className="small text-ink-faint">the agent finished this turn</span>
      </div>
      {lastReply ? (
        <blockquote className="small m-0 max-h-[140px] overflow-auto border-l-2 border-line pl-3 text-ink-muted">
          {withoutCheckpoint(
            lastReply.payload && typeof lastReply.payload.text === "string"
              ? lastReply.payload.text
              : lastReply.summary,
          )}
        </blockquote>
      ) : null}
      <label className="label text-ink-muted" htmlFor="follow-up-message">
        What should the agent do next?
      </label>
      <textarea
        id="follow-up-message"
        className="ao-field"
        style={{ minHeight: 72, resize: "vertical" }}
        placeholder="Also update the footer to use the new color."
        value={message}
        onChange={(e) => setMessage(e.target.value)}
        onKeyDown={(e) => {
          if (e.metaKey && e.key === "Enter" && message.trim() && !busy) {
            e.preventDefault();
            send.mutate();
          }
        }}
      />
      <p className="small m-0 text-ink-faint">
        {canResume
          ? `${providerName(task.provider)} continues the same conversation and remembers what it did.`
          : `${providerName(task.provider)} cannot resume here, so the next turn starts a new conversation from the task and its checkpoint, with your request.`}{" "}
        Follow-ups do not count as new attempts.
      </p>
      {error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(error)}
        </p>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          variant="primary"
          kbd="⌘↵"
          disabled={!message.trim() || busy}
          onClick={() => send.mutate()}
        >
          {send.isPending ? "Sending…" : "Send"}
        </Button>
        <div className="flex-1" />
        <span className="small text-ink-faint">
          {hasChecks
            ? "Finishing runs the project's checks."
            : "No checks are set up, so the task ends unverified."}
        </span>
        <Button disabled={busy} onClick={() => finish.mutate()}>
          {finish.isPending ? "Finishing…" : "Finish task"}
        </Button>
      </div>
    </section>
  );
}

/** The agent's checkpoint block is shown in the Checkpoint panel, not in its reply. */
export function withoutCheckpoint(text: string): string {
  return text.replace(/```aaop_checkpoint[\s\S]*?(```|$)/g, "").trim();
}
