import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useApp } from "../../app/store";
import { ConfirmDialog } from "../../components/aaop/ConfirmDialog";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { SectionHead } from "../../components/aaop/Layout";
import { StatusBadge } from "../../components/aaop/Status";
import {
  approvePlan,
  approvePlanMilestone,
  cancelPlan,
  describeError,
  mergePlanStep,
  outlineOf,
  resolvePlanConflict,
  savePlanSteps,
  setPlanPaused,
  skipPlanStep,
  startPlanDrafting,
  type PlanDetail as Plan,
  type PlanOutline,
  type PlanStep,
} from "../../lib/api";
import { usePlan, useProjects, useTaskDiff } from "../../lib/queries";
import { DiffView } from "../tasks/DiffView";
import { OutlineEditor } from "./OutlineEditor";

/** What the plan is built from, for display: document names, or "your description". */
export function sourcesLabel(plan: Plan): string {
  const docs = plan.documents.length ? plan.documents : [plan.sourcePath];
  const names = docs
    .filter(Boolean)
    .map((d) => (d.endsWith("/BRIEF.md") ? "your description" : (d.split("/").pop() ?? d)));
  return names.join(", ");
}

/** Steps that wait for the user, in the order they are shown in "Needs you". */
export function stepsNeedingYou(plan: Plan): PlanStep[] {
  const order = ["awaiting_merge", "conflict", "needs_you", "with_you"];
  return plan.steps
    .filter((s) => order.includes(s.status))
    .sort((a, b) => order.indexOf(a.status) - order.indexOf(b.status));
}

function useAction<T>(fn: (arg: T) => Promise<unknown>) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: fn,
    onSettled: () => void client.invalidateQueries(),
  });
}

function OpenTask({ taskId }: { taskId: string | null }) {
  const navigate = useApp((s) => s.navigate);
  if (!taskId) return null;
  return (
    <Button
      size="sm"
      variant="ghost"
      onClick={() => navigate({ name: "tasks", taskId, tab: "all" })}
    >
      Open task
    </Button>
  );
}

function StepChanges({ taskId }: { taskId: string }) {
  const [open, setOpen] = useState(false);
  const diff = useTaskDiff(taskId, open);
  return (
    <details onToggle={(e) => setOpen((e.target as HTMLDetailsElement).open)}>
      <summary className="small cursor-pointer text-ink-muted">Changes</summary>
      {diff.data ? <DiffView diff={diff.data} /> : <QueryState query={diff} what="changes" />}
    </details>
  );
}

function NeedsYouCard({ plan, step }: { plan: Plan; step: PlanStep }) {
  const merge = useAction(() => mergePlanStep(step.id));
  const resolve = useAction(() => resolvePlanConflict(step.id));
  const skip = useAction(() => skipPlanStep(step.id));
  const [confirmSkip, setConfirmSkip] = useState(false);
  const error = merge.error ?? resolve.error ?? skip.error;
  const busy = merge.isPending || resolve.isPending || skip.isPending;
  return (
    <div
      className="flex flex-col gap-2 rounded-md border border-line p-3"
      aria-label={`Step ${step.key}`}
      role="group"
    >
      <div className="flex items-center gap-2">
        <StatusBadge status={step.status} />
        <span className="mono small text-ink-faint">{step.key}</span>
        <span className="body truncate">{step.title}</span>
        <div className="flex-1" />
        <OpenTask taskId={step.taskId} />
      </div>
      {step.statusReason ? <p className="small m-0 text-ink-muted">{step.statusReason}</p> : null}
      {step.taskId && (step.status === "awaiting_merge" || step.status === "conflict") ? (
        <StepChanges taskId={step.taskId} />
      ) : null}
      {error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(error)}
        </p>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        {step.status === "awaiting_merge" ? (
          <Button variant="primary" disabled={busy} onClick={() => merge.mutate(undefined)}>
            {merge.isPending ? "Merging…" : `Merge into ${plan.branchName ?? "the plan branch"}`}
          </Button>
        ) : null}
        {step.status === "conflict" ? (
          <Button variant="primary" disabled={busy} onClick={() => resolve.mutate(undefined)}>
            Ask the agent to resolve
          </Button>
        ) : null}
        {step.status !== "with_you" ? (
          <Button variant="ghost" disabled={busy} onClick={() => setConfirmSkip(true)}>
            Skip step
          </Button>
        ) : null}
      </div>
      <ConfirmDialog
        open={confirmSkip}
        onOpenChange={setConfirmSkip}
        title={`Skip "${step.title}"?`}
        body="The step is left out of the plan branch. Steps that depend on it may start without its code."
        confirmLabel="Skip step"
        danger
        busy={skip.isPending}
        onConfirm={() => {
          setConfirmSkip(false);
          skip.mutate(undefined);
        }}
      />
    </div>
  );
}

function DraftEditor({ plan }: { plan: Plan }) {
  const [outline, setOutline] = useState<PlanOutline>(() => outlineOf(plan));
  const [dirty, setDirty] = useState(false);
  const save = useAction(() => savePlanSteps(plan.id, outline));
  const approve = useAction(() => approvePlan(plan.id));
  const draft = useAction(() => startPlanDrafting(plan.id));
  // A new proposal replaces the editor's copy unless the user has unsaved edits.
  const [seen, setSeen] = useState(plan.updatedAt);
  if (seen !== plan.updatedAt) {
    setSeen(plan.updatedAt);
    if (!dirty) setOutline(outlineOf(plan));
  }
  const stepCount = plan.steps.length;
  const error = save.error ?? approve.error ?? draft.error;
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-2">
        <Button disabled={draft.isPending || dirty} onClick={() => draft.mutate(undefined)}>
          {stepCount ? "Ask the planning agent again" : "Ask the planning agent"}
        </Button>
        <span className="small text-ink-faint">
          It reads {sourcesLabel(plan)} without changing anything and proposes the steps.
        </span>
        <div className="flex-1" />
        <Button
          disabled={!dirty || save.isPending}
          onClick={() => save.mutate(undefined, { onSuccess: () => setDirty(false) })}
        >
          {save.isPending ? "Saving…" : "Save steps"}
        </Button>
        <Button
          variant="primary"
          disabled={dirty || stepCount === 0 || plan.problems.length > 0 || approve.isPending}
          onClick={() => approve.mutate(undefined)}
          title={dirty ? "Save the steps first" : undefined}
        >
          {approve.isPending ? "Starting…" : "Approve plan"}
        </Button>
      </div>
      {plan.problems.length > 0 ? (
        <ul className="small m-0 pl-5 text-attention" aria-label="Problems">
          {plan.problems.map((p) => (
            <li key={p}>{p}</li>
          ))}
        </ul>
      ) : null}
      {error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(error)}
        </p>
      ) : null}
      <OutlineEditor
        outline={outline}
        onChange={(next) => {
          setOutline(next);
          setDirty(true);
        }}
      />
    </div>
  );
}

function StepList({ plan }: { plan: Plan }) {
  return (
    <div className="flex flex-col gap-4">
      {plan.milestones.map((m, i) => {
        const steps = plan.steps.filter((s) => s.milestoneId === m.id);
        const merged = steps.filter((s) => s.status === "merged").length;
        return (
          <section key={m.id} aria-label={m.name} className="flex flex-col gap-1">
            <SectionHead
              title={`${i + 1}. ${m.name}`}
              meta={`${merged}/${steps.length} merged${m.approvedAt ? " · approved" : m.id === plan.currentMilestoneId ? " · current" : ""}`}
            />
            {steps.map((s) => (
              <div key={s.id} className="flex items-center gap-2 border-b border-line py-1.5">
                <StatusBadge status={s.status} iconOnly reason={s.statusReason ?? undefined} />
                <span className="mono small w-[90px] truncate text-ink-faint">{s.key}</span>
                <span className="body min-w-0 flex-1 truncate">{s.title}</span>
                {s.dependsOn.length ? (
                  <span className="small truncate text-ink-faint" title="Depends on">
                    after {s.dependsOn.join(", ")}
                  </span>
                ) : null}
                <OpenTask taskId={s.taskId} />
              </div>
            ))}
          </section>
        );
      })}
    </div>
  );
}

export function PlanDetail({ planId }: { planId: string }) {
  const plan = usePlan(planId);
  const projects = useProjects();
  const navigate = useApp((s) => s.navigate);
  const approveMilestone = useAction(() => approvePlanMilestone(planId));
  const pause = useAction((paused: boolean) => setPlanPaused(planId, paused));
  const cancel = useAction(() => cancelPlan(planId));
  const [confirmCancel, setConfirmCancel] = useState(false);
  if (!plan.data) return <QueryState query={plan} what="the plan" />;
  const p = plan.data;
  const project = projects.data?.find((x) => x.id === p.projectId);
  const running = ["active", "paused", "milestone_review"].includes(p.status);
  const waiting = stepsNeedingYou(p);
  const current = p.milestones.find((m) => m.id === p.currentMilestoneId);
  const merged = p.steps.filter((s) => s.status === "merged").length;
  const error = approveMilestone.error ?? pause.error ?? cancel.error;
  return (
    <div className="flex flex-col gap-5 p-6">
      <header className="flex flex-col gap-1">
        <div className="flex items-center gap-2">
          <StatusBadge status={p.status} reason={p.statusReason ?? undefined} />
          <h2 className="title m-0 truncate">{p.title}</h2>
          <div className="flex-1" />
          {p.status === "active" || p.status === "paused" ? (
            <Button disabled={pause.isPending} onClick={() => pause.mutate(p.status === "active")}>
              {p.status === "active" ? "Pause" : "Resume"}
            </Button>
          ) : null}
          {!["done", "cancelled"].includes(p.status) ? (
            <Button variant="ghost" onClick={() => setConfirmCancel(true)}>
              Cancel plan
            </Button>
          ) : null}
        </div>
        <div className="small flex flex-wrap gap-x-4 text-ink-muted">
          <span>{project?.name ?? "Project"}</span>
          <span title={p.documents.join(", ")}>From {sourcesLabel(p)}</span>
          {p.branchName ? <span className="mono">{p.branchName}</span> : null}
          {running || p.status === "done" ? (
            <span>
              {merged}/{p.steps.length} steps merged · up to {p.maxParallel} at a time
            </span>
          ) : null}
        </div>
        {p.statusReason ? <p className="small m-0 text-ink-muted">{p.statusReason}</p> : null}
        {error ? (
          <p role="alert" className="small m-0 text-failed">
            {describeError(error)}
          </p>
        ) : null}
      </header>

      {p.status === "drafting" ? (
        <EmptyState
          kind="stale"
          title={`The planning agent is reading ${sourcesLabel(p)}. The proposal appears here when it is done.`}
          action={
            p.plannerSessionId ? (
              <Button
                size="sm"
                onClick={() =>
                  p.plannerSessionId
                    ? navigate({ name: "sessions", sessionId: p.plannerSessionId })
                    : undefined
                }
              >
                Watch it
              </Button>
            ) : null
          }
        />
      ) : null}

      {p.status === "draft" ? <DraftEditor plan={p} /> : null}

      {running && (waiting.length > 0 || p.status === "milestone_review") ? (
        <section className="ao-card" aria-label="Needs you" style={{ gap: "var(--space-3)" }}>
          <SectionHead
            title="Needs you"
            meta={waiting.length ? `${waiting.length} step(s)` : undefined}
          />
          {p.status === "milestone_review" && current ? (
            <div className="flex flex-wrap items-center gap-2 rounded-md border border-line p-3">
              <StatusBadge status="milestone_review" />
              <span className="body">
                Every step of "{current.name}" is merged into the plan branch.
              </span>
              <div className="flex-1" />
              <Button
                variant="primary"
                disabled={approveMilestone.isPending}
                onClick={() => approveMilestone.mutate(undefined)}
              >
                {p.milestones.filter((m) => !m.approvedAt).length > 1
                  ? "Approve milestone"
                  : "Approve and finish the plan"}
              </Button>
            </div>
          ) : null}
          {waiting.map((s) => (
            <NeedsYouCard key={s.id} plan={p} step={s} />
          ))}
        </section>
      ) : null}

      {p.status === "done" && p.branchName ? (
        <p className="body m-0">
          Everything is on <span className="mono">{p.branchName}</span>. Merging it into your main
          branch is up to you.
        </p>
      ) : null}

      {p.status !== "draft" ? <StepList plan={p} /> : null}

      <ConfirmDialog
        open={confirmCancel}
        onOpenChange={setConfirmCancel}
        title="Cancel this plan?"
        body="Running step agents are stopped and the steps that are not merged are cancelled. The plan branch and worktrees are kept."
        confirmLabel="Cancel plan"
        danger
        busy={cancel.isPending}
        onConfirm={() => {
          setConfirmCancel(false);
          cancel.mutate(undefined);
        }}
      />
    </div>
  );
}
