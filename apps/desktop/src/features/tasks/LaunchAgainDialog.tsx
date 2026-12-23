import { providerName } from "../../lib/providers";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { describeError, launchSession, type AgentSession, type TaskListItem } from "../../lib/api";
import { useCheckpoints, useProviders } from "../../lib/queries";

/** Why "continue the previous conversation" is not offered, or null when it is (TDS §12.3). */
export function resumeBlocker(
  task: TaskListItem,
  previous: AgentSession | undefined,
  providerCanResume: boolean,
): string | null {
  if (!providerCanResume)
    return `${providerName(task.provider)} cannot resume a session from AAOP in this version.`;
  if (!previous?.providerSessionId) return "There is no previous session to continue.";
  if (!["completed", "failed", "interrupted", "unknown"].includes(previous.status)) {
    return "The previous session has not ended.";
  }
  if (task.worktreeRemovedAt || (task.branchName && !task.worktreePath)) {
    return "The task's worktree was removed, so the previous conversation's files are gone.";
  }
  return null;
}

export function LaunchAgainDialog({
  task,
  previous,
  open,
  onOpenChange,
}: {
  task: TaskListItem;
  previous: AgentSession | undefined;
  open: boolean;
  onOpenChange: (o: boolean) => void;
}) {
  const client = useQueryClient();
  const providers = useProviders();
  const checkpoints = useCheckpoints(task.id);
  const canResume = Boolean(
    providers.data?.some(
      (p) =>
        p.provider === task.provider &&
        p.availability === "available" &&
        p.capabilities.capabilities.resume_session === "supported",
    ),
  );
  const blocker = resumeBlocker(task, previous, canResume);
  const [mode, setMode] = useState<"fresh" | "resume">("fresh");
  const [followUp, setFollowUp] = useState("");
  const latest = checkpoints.data?.[0];
  const count = latest
    ? latest.confirmed.length +
      latest.rejectedHypotheses.length +
      latest.nextSteps.length +
      latest.unverified.length
    : 0;
  const launch = useMutation({
    meta: { success: "Agent launched" },
    mutationFn: () =>
      launchSession({
        projectId: task.projectId ?? "",
        taskId: task.id,
        resume: mode === "resume",
        ...(mode === "resume" ? { prompt: followUp.trim() } : {}),
      }),
    onSuccess: () => onOpenChange(false),
    onSettled: () => void client.invalidateQueries(),
  });
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog" style={{ width: "min(620px, 92vw)" }}>
          <Dialog.Title className="heading m-0">Launch again</Dialog.Title>
          <Dialog.Description className="small m-0 text-ink-muted">
            A new attempt ({task.attemptsUsed + 1}
            {task.budgetMaxAttempts !== null ? ` of ${task.budgetMaxAttempts}` : ""}) in the same
            worktree.
          </Dialog.Description>
          <fieldset className="m-0 flex flex-col gap-3 border-0 p-0">
            <label className="flex items-start gap-2">
              <input
                type="radio"
                name="mode"
                checked={mode === "fresh"}
                onChange={() => setMode("fresh")}
              />
              <span>
                <span className="font-medium">Start fresh from the checkpoint</span>
                <span className="small block text-ink-muted">
                  {latest
                    ? `A new conversation that gets the task and checkpoint version ${latest.version} (${count} ${count === 1 ? "entry" : "entries"}), not the previous transcript.`
                    : "A new conversation with the task contract. There is no checkpoint yet."}
                </span>
              </span>
            </label>
            <label className="flex items-start gap-2">
              <input
                type="radio"
                name="mode"
                disabled={blocker !== null}
                checked={mode === "resume"}
                onChange={() => setMode("resume")}
              />
              <span>
                <span className={blocker ? "font-medium text-ink-faint" : "font-medium"}>
                  Continue the previous conversation
                </span>
                <span className="small block text-ink-muted">
                  {blocker ??
                    `${providerName(task.provider)} resumes the last session's conversation under a new session id, with your follow-up.`}
                </span>
              </span>
            </label>
          </fieldset>
          {mode === "resume" ? (
            <>
              <label className="label text-ink-muted" htmlFor="follow-up">
                Follow-up instruction
              </label>
              <textarea
                id="follow-up"
                className="ao-field"
                style={{ minHeight: 80, resize: "vertical" }}
                placeholder="Continue the task from where you stopped."
                value={followUp}
                onChange={(e) => setFollowUp(e.target.value)}
              />
            </>
          ) : null}
          {launch.isError ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(launch.error)}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button variant="primary" disabled={launch.isPending} onClick={() => launch.mutate()}>
              {launch.isPending ? "Preparing…" : mode === "resume" ? "Continue" : "Start fresh"}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
