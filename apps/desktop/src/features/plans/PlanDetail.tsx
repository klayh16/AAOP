import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { useApp } from "../../app/store";
import { ConfirmDialog } from "../../components/aaop/ConfirmDialog";
import { Button, Segmented } from "../../components/aaop/Controls";
import { QueryState } from "../../components/aaop/EmptyState";
import { SectionHead } from "../../components/aaop/Layout";
import { StatusBadge } from "../../components/aaop/Status";
import {
  approvePlan,
  approvePlanMilestone,
  cancelPlan,
  describeError,
  discussPlan,
  fixPlanStep,
  recheckPlanMilestone,
  mergePlanStep,
  outlineOf,
  resolvePlanConflict,
  savePlanSteps,
  setPlanPaused,
  skipPlanStep,
  startPlanDrafting,
  type PlanDetail as Plan,
  type PlanOutline,
  type PlanMilestone,
  type PlanStep,
  type StepReview,
  discardPlanReopen,
  setChecklistDone,
  requestPlanChanges,
} from "../../lib/api";
import { usePlan, useProjects, useTaskDiff } from "../../lib/queries";
import { DiffView } from "../tasks/DiffView";
import { CollapseButton, ResizablePane } from "../../components/aaop/ResizablePane";
import { E2eSuggestion, NoChecksWarning } from "./NoChecksWarning";
import { loadPlanView, savePlanView, type PlanView } from "./planView";
import { nextKey, PlanOutlineView } from "./PlanOutlineView";
import { addStep, type EditResult } from "./outlineEdit";
import type { GraphEditor } from "./PlanGraph";
import { PlanSettingsPage } from "./PlanSettingsPage";
import { ReopenDialog } from "./ReopenDialog";
import { ClarifyView, inClarify, PlanStages, RequirementsDialog } from "./ClarifyView";

/** What the plan is built from, for display: document names, or "your description". */
export function sourcesLabel(plan: Plan): string {
  const docs = plan.documents.length ? plan.documents : [plan.sourcePath];
  const names = docs
    .filter(Boolean)
    .map((d) => (d.endsWith("/BRIEF.md") ? "your description" : (d.split("/").pop() ?? d)));
  return names.join(", ");
}

/** Bold (`**x**`) and code (`` `x` ``) in an agent's reply; everything else stays plain text. */
export function Inline({ text }: { text: string }) {
  const parts = text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g).filter(Boolean);
  return (
    <>
      {parts.map((part, i) =>
        part.startsWith("**") && part.endsWith("**") && part.length > 4 ? (
          <strong key={i}>{part.slice(2, -2)}</strong>
        ) : part.startsWith("`") && part.endsWith("`") && part.length > 2 ? (
          <code key={i} className="mono-small">
            {part.slice(1, -1)}
          </code>
        ) : (
          <span key={i}>{part}</span>
        ),
      )}
    </>
  );
}

/** Steps that wait for the user, in the order they are shown in "Needs you". */
export function stepsNeedingYou(plan: Plan): PlanStep[] {
  const order = ["awaiting_merge", "conflict", "needs_you", "with_you"];
  return plan.steps
    .filter((s) => order.includes(s.status))
    .sort((a, b) => order.indexOf(a.status) - order.indexOf(b.status));
}

function useAction<T>(fn: (arg: T) => Promise<unknown>, success?: string | ((arg: T) => string)) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: fn,
    meta: {
      success:
        typeof success === "function" ? (_data, variables) => success(variables as T) : success,
    },
    onSettled: () => void client.invalidateQueries(),
  });
}

export function OpenTask({ taskId }: { taskId: string | null }) {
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

const SEVERITY_TONE: Record<string, string> = {
  blocker: "text-failed",
  major: "text-attention",
  minor: "text-ink-faint",
};

/** The reviewer's verdict, summary and findings (advice; the checks are the evidence). */
export function ReviewPanel({ review }: { review: StepReview }) {
  const label =
    review.verdict === "approve"
      ? "Reviewer approved"
      : review.verdict === "changes_requested"
        ? "Reviewer asked for changes"
        : "No verdict from the reviewer";
  return (
    <div className="flex flex-col gap-1 rounded-md bg-bg-100 px-3 py-2" aria-label="Review">
      <span className="label text-ink-muted">{label}</span>
      {review.summary ? (
        <p className="small m-0">
          <Inline text={review.summary} />
        </p>
      ) : null}
      {review.criteria?.length ? (
        <ul className="small m-0 flex flex-col gap-0.5 pl-0" aria-label="Acceptance criteria">
          {review.criteria.map((c) => (
            <li key={c.id} className="flex gap-1.5">
              <span
                className={c.met ? "text-success" : "text-failed"}
                aria-label={c.met ? "met" : "not met"}
              >
                {c.met ? "✓" : "✗"}
              </span>
              <span className="mono-small text-ink-faint">{c.id}</span>
              <span>
                <Inline text={c.note || (c.met ? "Met." : "Not met.")} />
              </span>
            </li>
          ))}
        </ul>
      ) : null}
      {review.findings.length ? (
        <ul className="small m-0 flex flex-col gap-0.5 pl-4">
          {review.findings.map((f, i) => (
            <li key={i}>
              <span className={`font-medium ${SEVERITY_TONE[f.severity] ?? ""}`}>{f.severity}</span>{" "}
              {f.file ? (
                <code className="mono-small">
                  {f.file}
                  {f.line ? `:${f.line}` : ""}
                </code>
              ) : null}{" "}
              <Inline text={f.summary} />
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

export function NeedsYouCard({ plan, step }: { plan: Plan; step: PlanStep }) {
  const merge = useAction(() => mergePlanStep(step.id), "Step merged");
  const resolve = useAction(() => resolvePlanConflict(step.id), "Sent to the agent");
  const skip = useAction(() => skipPlanStep(step.id), "Step skipped");
  const fix = useAction(() => fixPlanStep(step.id), "Sent to the agent");
  const [confirmSkip, setConfirmSkip] = useState(false);
  const changesAsked = step.status === "needs_you" && step.review?.verdict === "changes_requested";
  const error = merge.error ?? resolve.error ?? skip.error ?? fix.error;
  const busy = merge.isPending || resolve.isPending || skip.isPending || fix.isPending;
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
        {step.autoRetriesUsed > 0 ? (
          <span className="small text-ink-faint">
            retry {step.autoRetriesUsed}/{plan.maxAutoRetries}
          </span>
        ) : null}
        <div className="flex-1" />
        <OpenTask taskId={step.taskId} />
      </div>
      {step.statusReason ? <p className="small m-0 text-ink-muted">{step.statusReason}</p> : null}
      {step.review ? <ReviewPanel review={step.review} /> : null}
      {step.taskId &&
      (step.status === "awaiting_merge" || step.status === "conflict" || changesAsked) ? (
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
        {changesAsked ? (
          <>
            <Button variant="primary" disabled={busy} onClick={() => fix.mutate(undefined)}>
              Ask the agent to fix
            </Button>
            <Button disabled={busy} onClick={() => merge.mutate(undefined)}>
              {merge.isPending ? "Merging…" : "Merge anyway"}
            </Button>
          </>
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

function Discussion({ plan, onCollapse }: { plan: Plan; onCollapse?: () => void }) {
  const navigate = useApp((s) => s.navigate);
  const [text, setText] = useState("");
  const send = useAction(
    (message: string) => discussPlan(plan.id, message),
    "Sent to the planning agent",
  );
  const start = useAction(() => startPlanDrafting(plan.id));
  const [confirmStart, setConfirmStart] = useState(false);
  const end = useRef<HTMLDivElement>(null);
  const busy = plan.status === "drafting";
  const fresh = plan.steps.length === 0 && plan.messages.length === 0;
  useEffect(() => {
    end.current?.scrollIntoView?.({ block: "end" });
  }, [plan.messages.length, busy]);
  const submit = () => {
    const message = text.trim();
    if (!message || busy) return;
    send.mutate(message, { onSuccess: () => setText("") });
  };
  const error = send.error ?? start.error;
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex h-12 flex-none items-center gap-2 border-b border-line px-4">
        {onCollapse ? <CollapseButton label="Discussion" edge="left" onClick={onCollapse} /> : null}
        <h3 className="heading m-0">Discuss with the planning agent</h3>
        <div className="flex-1" />
        {fresh ? null : (
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => setConfirmStart(true)}>
            Start over
          </Button>
        )}
      </header>
      <div
        className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto p-4"
        aria-label="Discussion"
        role="log"
      >
        {fresh && !busy ? (
          <div className="flex flex-col gap-2">
            <p className="body m-0 text-ink-muted">
              The planning agent reads {sourcesLabel(plan)} without changing anything and proposes
              milestones and steps. Then you can ask it for changes here, or edit the steps
              yourself.
            </p>
            <div>
              <Button
                variant="primary"
                disabled={start.isPending}
                onClick={() => start.mutate(undefined)}
              >
                Ask the planning agent
              </Button>
            </div>
          </div>
        ) : null}
        {plan.messages.map((m) => (
          <div
            key={m.id}
            className={
              m.role === "user"
                ? "ml-6 self-end rounded-lg bg-bg-200 px-3 py-2"
                : "mr-2 flex flex-col gap-1 rounded-lg border border-line bg-bg-000 px-3 py-2"
            }
          >
            <span className="label text-ink-faint">
              {m.role === "user" ? "You" : "Planning agent"}
            </span>
            {m.text ? (
              <p className="body m-0 whitespace-pre-wrap break-words">
                <Inline text={m.text} />
              </p>
            ) : null}
            {m.note ? <span className="small font-medium text-ink-muted">{m.note}</span> : null}
          </div>
        ))}
        {busy ? (
          <div className="flex items-center gap-2" role="status">
            <StatusBadge status="drafting" label="The planning agent is working…" />
            {plan.plannerSessionId ? (
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  plan.plannerSessionId
                    ? navigate({ name: "sessions", sessionId: plan.plannerSessionId })
                    : undefined
                }
              >
                Watch it
              </Button>
            ) : null}
          </div>
        ) : null}
        <div ref={end} />
      </div>
      {error ? (
        <p role="alert" className="small m-0 px-4 text-failed">
          {describeError(error)}
        </p>
      ) : null}
      {fresh && !busy ? null : (
        <div className="flex flex-none flex-col gap-2 border-t border-line p-3">
          <textarea
            aria-label="Message to the planning agent"
            className="ao-field"
            rows={3}
            style={{ resize: "vertical" }}
            placeholder={
              busy
                ? "Wait for the answer…"
                : "Merge m1-db and m1-domain, and add a step for end-to-end tests."
            }
            value={text}
            disabled={busy}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.metaKey && e.key === "Enter") {
                e.preventDefault();
                submit();
              }
            }}
          />
          <div className="flex items-center gap-2">
            <span className="small text-ink-faint">It sees your edits to the steps.</span>
            <div className="flex-1" />
            <Button
              variant="primary"
              kbd="⌘↵"
              disabled={busy || !text.trim() || send.isPending}
              onClick={submit}
            >
              Send
            </Button>
          </div>
        </div>
      )}
      <ConfirmDialog
        open={confirmStart}
        onOpenChange={setConfirmStart}
        title="Start the plan over?"
        body="The planning agent reads the documents again and proposes new steps, which replace the current ones, including your edits."
        confirmLabel="Start over"
        danger
        busy={start.isPending}
        onConfirm={() => {
          setConfirmStart(false);
          start.mutate(undefined);
        }}
      />
    </div>
  );
}

/** Below this width the draft shows Steps and Discussion as tabs instead of side by side. */
export const SIDE_BY_SIDE_WIDTH = 760;

function useWidth<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState<number | null>(null);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setWidth(entry.contentRect.width);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return [ref, width] as const;
}

/** A new step for a milestone of a draft, from the graph. */
function AddStepDialog({
  milestone,
  onClose,
  onAdd,
}: {
  milestone: string;
  onClose: () => void;
  onAdd: (title: string, objective: string) => void;
}) {
  const [title, setTitle] = useState("");
  const [objective, setObjective] = useState("");
  return (
    <Dialog.Root open onOpenChange={(open) => (open ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog ao-reopen-dialog">
          <Dialog.Title className="heading m-0">Add a step</Dialog.Title>
          <Dialog.Description className="body m-0 text-ink-muted">
            To {milestone}. Connect it on the graph afterwards; open it in the list to add criteria
            and constraints.
          </Dialog.Description>
          <label className="label text-ink-muted" htmlFor="add-step-title">
            Title
          </label>
          <input
            id="add-step-title"
            className="ao-field"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
          />
          <label className="label text-ink-muted" htmlFor="add-step-objective">
            What it should do
          </label>
          <textarea
            id="add-step-objective"
            className="ao-field"
            rows={4}
            value={objective}
            onChange={(e) => setObjective(e.target.value)}
          />
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button
              variant="primary"
              disabled={!title.trim() || !objective.trim()}
              onClick={() => onAdd(title, objective)}
            >
              Add step
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function DraftView({ plan }: { plan: Plan }) {
  const [local, setLocal] = useState<PlanOutline | null>(null);
  const save = useAction((outline: PlanOutline) => savePlanSteps(plan.id, outline));
  const approve = useAction(() => approvePlan(plan.id), "Plan approved");
  const discard = useAction(() => discardPlanReopen(plan.id), "New milestones dropped");
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [ref, width] = useWidth<HTMLDivElement>();
  const [tab, setTab] = useState<"steps" | "discussion">("steps");
  const [view, setView] = useViewChoice(plan.id);
  // Editing happens in the list: go there and bring the step into view.
  const editInList = (s: PlanStep) => {
    setView("list");
    requestAnimationFrame(() =>
      document
        .querySelector<HTMLElement>(`article[aria-label="Step ${CSS.escape(s.key)}"]`)
        ?.scrollIntoView({ block: "center" }),
    );
  };
  const busy = plan.status === "drafting";
  const full = local ?? outlineOf(plan);
  // A reopened plan: milestones done in earlier rounds are shown, not edited (ADR-028).
  const doneNames = new Set(plan.milestones.filter((m) => m.approvedAt).map((m) => m.name));
  // Editing on the graph (ADR-032): each change is saved at once and can be undone.
  const [history, setHistory] = useState<PlanOutline[]>([]);
  const [notice, setNotice] = useState<GraphEditor["notice"]>(null);
  const [addingTo, setAddingTo] = useState<number | null>(null);
  const locked = new Set(full.milestones.flatMap((m, i) => (doneNames.has(m.name) ? [i] : [])));
  const commit = (next: PlanOutline) => {
    setLocal(next);
    save.mutate(next, { onSettled: () => setLocal(null) });
  };
  const applyEdit = (result: EditResult) => {
    if (!result.ok) {
      setNotice({ kind: "error", text: result.error });
      return;
    }
    setHistory((h) => [...h.slice(-29), full]);
    commit(result.outline);
    setNotice(
      result.warning
        ? { kind: "warning", text: `${result.info} ${result.warning}` }
        : { kind: "info", text: result.info },
    );
  };
  const undo = () => {
    const previous = history.at(-1);
    if (!previous) return;
    setHistory((h) => h.slice(0, -1));
    commit(previous);
    setNotice({ kind: "info", text: "Undone." });
  };
  // A plain confirmation fades; warnings and refusals stay until dismissed or replaced.
  useEffect(() => {
    if (notice?.kind !== "info") return;
    const timer = setTimeout(() => setNotice(null), 7000);
    return () => clearTimeout(timer);
  }, [notice]);
  const undoRef = useRef(undo);
  useEffect(() => {
    undoRef.current = undo;
  });
  useEffect(() => {
    if (view !== "graph" || busy) return;
    const onKey = (e: KeyboardEvent) => {
      const typing = (e.target instanceof Element ? e.target : null)?.closest(
        "input, textarea, select, [contenteditable]",
      );
      if ((e.metaKey || e.ctrlKey) && !e.shiftKey && e.key.toLowerCase() === "z" && !typing) {
        e.preventDefault();
        undoRef.current();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [view, busy]);
  const editor: GraphEditor | undefined = busy
    ? undefined
    : {
        outline: full,
        locked,
        apply: applyEdit,
        addStep: setAddingTo,
        undo: history.length ? undo : null,
        notice,
        dismiss: () => setNotice(null),
      };
  const finished = { milestones: full.milestones.filter((m) => doneNames.has(m.name)) };
  const outline = { milestones: full.milestones.filter((m) => !doneNames.has(m.name)) };
  const reopened = plan.round > 0;
  const stepCount = outline.milestones.reduce((n, m) => n + m.steps.length, 0);
  const error = save.error ?? approve.error ?? discard.error;
  const narrow = width !== null && width < SIDE_BY_SIDE_WIDTH;
  const steps = (
    <div className="flex min-w-[320px] flex-1 flex-col gap-4 overflow-auto px-6 py-5">
      <div className="flex flex-wrap items-center gap-2">
        <span className="small text-ink-muted">
          {busy
            ? "The steps are locked while the planning agent works."
            : "Open a step to read it in full; edits are saved at once."}
        </span>
        <ViewToggle view={view} onChange={setView} />
        <div className="flex-1" />
        {save.isPending ? <span className="small text-ink-faint">Saving…</span> : null}
        <Button
          variant="primary"
          disabled={
            busy ||
            stepCount === 0 ||
            plan.problems.length > 0 ||
            save.isPending ||
            approve.isPending
          }
          onClick={() => approve.mutate(undefined)}
        >
          {approve.isPending ? "Starting…" : reopened ? "Approve new milestones" : "Approve plan"}
        </Button>
        {reopened ? (
          <Button
            variant="ghost"
            disabled={busy || discard.isPending}
            onClick={() => setConfirmDiscard(true)}
          >
            Discard changes
          </Button>
        ) : null}
      </div>
      {plan.problems.length > 0 ? (
        <ul className="small m-0 pl-5 text-attention" aria-label="Problems">
          {plan.problems.map((problem) => (
            <li key={problem}>{problem}</li>
          ))}
        </ul>
      ) : null}
      {error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(error)}
        </p>
      ) : null}
      {view === "graph" ? (
        <PlanGraph plan={plan} onOpen={editInList} onEditInList={editInList} editor={editor} />
      ) : null}
      {view === "list" && reopened ? (
        <details className="ao-finished">
          <summary className="small text-ink-muted">
            Done in earlier rounds · {finished.milestones.length} milestone(s),{" "}
            {finished.milestones.reduce((n, m) => n + m.steps.length, 0)} step(s), merged and locked
          </summary>
          <PlanOutlineView outline={finished} readOnly onChange={() => undefined} />
        </details>
      ) : null}
      {view === "list" && reopened ? (
        <div className="ao-round-divider" role="separator">
          <span className="label">Reopened · round {plan.round}</span>
        </div>
      ) : null}
      {reopened && busy && outline.milestones.length === 0 ? (
        <p className="small m-0 text-ink-muted">
          The planning agent is reading the plan branch and your feedback…
        </p>
      ) : null}
      {view === "list" ? (
        <PlanOutlineView
          outline={outline}
          after={reopened ? finished : undefined}
          readOnly={busy}
          onChange={(next) => {
            const merged = { milestones: [...finished.milestones, ...next.milestones] };
            setLocal(merged);
            save.mutate(merged, { onSettled: () => setLocal(null) });
          }}
        />
      ) : null}
      {addingTo !== null ? (
        <AddStepDialog
          milestone={`${addingTo + 1}. ${full.milestones[addingTo]?.name ?? ""}`}
          onClose={() => setAddingTo(null)}
          onAdd={(title, objective) => {
            applyEdit(
              addStep(full, addingTo, { key: nextKey(full, addingTo), title, objective }, locked),
            );
            setAddingTo(null);
          }}
        />
      ) : null}
      <ConfirmDialog
        open={confirmDiscard}
        onOpenChange={setConfirmDiscard}
        title="Discard the new milestones?"
        body="The milestones proposed since you reopened the plan are dropped, and the plan is done again. The finished work and the plan branch stay as they are."
        confirmLabel="Discard changes"
        danger
        busy={discard.isPending}
        onConfirm={() => {
          setConfirmDiscard(false);
          discard.mutate(undefined);
        }}
      />
    </div>
  );
  const discussion = <Discussion plan={plan} />;
  // Messages seen when the discussion was folded: newer ones put a dot on the rail.
  const [seen, setSeen] = useState(plan.messages.length);
  const unread = plan.messages.length > seen;
  const rail = (
    <>
      <span
        className="ao-rail-button"
        role="img"
        aria-label={`${plan.messages.length} message(s)${busy ? ", the planning agent is working" : unread ? ", new since you hid it" : ""}`}
        title={busy ? "The planning agent is working" : unread ? "New messages" : "Discussion"}
      >
        <svg width={15} height={15} viewBox="0 0 14 14" aria-hidden="true">
          <path
            d="M2.5 3.5h9a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H6l-2.5 2v-2h-1a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1Z"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.3}
            strokeLinejoin="round"
          />
        </svg>
        {busy ? (
          <span className="ao-rail-dot" data-kind="busy" aria-hidden />
        ) : unread ? (
          <span className="ao-rail-dot" aria-hidden />
        ) : null}
      </span>
      <span className="ao-rail-count">{plan.messages.length}</span>
      <span className="ao-rail-label">Discussion</span>
    </>
  );
  // One element keeps the width observer whichever layout is shown.
  return (
    <div ref={ref} className="flex min-h-0 flex-1 flex-col">
      {narrow ? (
        <div className="flex min-h-0 flex-1 flex-col">
          <div className="flex-none border-b border-line px-6 py-2">
            <Segmented
              label="Draft view"
              value={tab}
              onChange={setTab}
              options={[
                { value: "steps", label: `Steps · ${stepCount}` },
                { value: "discussion", label: `Discussion · ${plan.messages.length}` },
              ]}
            />
          </div>
          {tab === "steps" ? (
            steps
          ) : (
            <div className="flex min-h-0 flex-1 flex-col bg-bg-100">{discussion}</div>
          )}
        </div>
      ) : (
        <div className="flex min-h-0 flex-1">
          {steps}
          <ResizablePane
            storageKey="plan-discussion"
            defaultWidth={380}
            min={300}
            max={680}
            maxShare={0.55}
            edge="left"
            label="Discussion with the planning agent"
            className="border-l border-line bg-bg-100"
            collapsible={{
              rail,
              onChange: () => setSeen(plan.messages.length),
            }}
          >
            {({ collapse }) => <Discussion plan={plan} onCollapse={collapse} />}
          </ResizablePane>
        </div>
      )}
    </div>
  );
}

// The graph and its layout library load only when someone opens it.
const LazyGraph = lazy(() => import("./PlanGraph").then((m) => ({ default: m.PlanGraph })));
function PlanGraph(props: Parameters<typeof LazyGraph>[0]) {
  return (
    <Suspense fallback={<p className="small m-0 text-ink-muted">Loading the graph…</p>}>
      <LazyGraph {...props} />
    </Suspense>
  );
}

/** List or graph, remembered per plan. */
function useViewChoice(planId: string) {
  const [view, setView] = useState<PlanView>(() => loadPlanView(planId));
  return [
    view,
    (next: PlanView) => {
      savePlanView(planId, next);
      setView(next);
    },
  ] as const;
}

function ViewToggle({ view, onChange }: { view: PlanView; onChange: (v: PlanView) => void }) {
  return (
    <Segmented
      label="Show steps as"
      value={view}
      onChange={onChange}
      options={[
        { value: "list", label: "List" },
        { value: "graph", label: "Graph" },
      ]}
    />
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
              meta={`${merged}/${steps.length} merged${m.approvedAt ? " · approved" : m.id === plan.currentMilestoneId ? " · current" : ""}${(() => {
                const items = tryItems(plan, m);
                if (items.length === 0) return "";
                const tried = items.filter((i) => (m.checklistDone ?? []).includes(i)).length;
                // Only where it means something: the milestone under review, or one tried.
                const reviewing =
                  plan.status === "milestone_review" && m.id === plan.currentMilestoneId;
                return tried > 0 || reviewing ? ` · ${tried}/${items.length} tried` : "";
              })()}`}
            />
            {steps.map((s) => (
              <div key={s.id} className="flex items-center gap-2 border-b border-line py-1.5">
                <StatusBadge status={s.status} iconOnly reason={s.statusReason ?? undefined} />
                <span className="mono small w-[90px] truncate text-ink-faint">{s.key}</span>
                <span className="body min-w-0 flex-1 truncate">{s.title}</span>
                {s.review?.verdict === "approve" ? (
                  <span className="small text-ink-faint" title={s.review.summary}>
                    reviewed
                  </span>
                ) : null}
                {s.autoRetriesUsed > 0 ? (
                  <span className="small text-ink-faint">retry {s.autoRetriesUsed}</span>
                ) : null}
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

const CHECK_LABEL: Record<string, string> = {
  passed: "The plan branch passes its checks.",
  failed: "The plan branch fails its checks.",
  skipped: "No checks are set up, so the plan branch was not checked.",
  running: "Checking the plan branch…",
};

/** What to try before approving: the milestone's checklist and its steps' "you" criteria. */
/** What to try for a milestone: its checklist and its steps' "you" criteria. */
export function tryItems(plan: Plan, milestone: PlanMilestone): string[] {
  return [
    ...milestone.checklist,
    ...plan.steps
      .filter((s) => s.milestoneId === milestone.id)
      .flatMap((s) => s.acceptanceCriteria.filter((c) => c.check === "you").map((c) => c.text)),
  ].filter((item, i, all) => item.trim() && all.indexOf(item) === i);
}

/** What to try before approving; ticks are saved with the milestone. */
function TryChecklist({ plan, milestone }: { plan: Plan; milestone: PlanMilestone }) {
  const client = useQueryClient();
  const items = tryItems(plan, milestone);
  const [done, setDone] = useState<Set<string>>(new Set(milestone.checklistDone ?? []));
  const save = useMutation({
    mutationFn: (next: string[]) => setChecklistDone(milestone.id, next),
    onSettled: () => void client.invalidateQueries({ queryKey: ["plans"] }),
  });
  if (items.length === 0) return null;
  const count = items.filter((i) => done.has(i)).length;
  return (
    <fieldset className="ao-try-list">
      <legend className="label text-ink-muted">
        Try it yourself before approving · {count}/{items.length}
      </legend>
      {items.map((item) => (
        <label key={item} className="small flex items-start gap-2">
          <input
            type="checkbox"
            className="mt-0.5"
            checked={done.has(item)}
            onChange={(e) => {
              const next = new Set(done);
              if (e.target.checked) next.add(item);
              else next.delete(item);
              setDone(next);
              save.mutate([...next]);
            }}
          />
          <span>{item}</span>
        </label>
      ))}
    </fieldset>
  );
}

/** What the user found when trying a milestone becomes a fix step in it (ADR-031). */
function RequestChangesDialog({
  plan,
  milestone,
  onClose,
}: {
  plan: Plan;
  milestone: PlanMilestone;
  onClose: () => void;
}) {
  const [text, setText] = useState("");
  const send = useAction(
    (feedback: string) => requestPlanChanges(plan.id, feedback),
    "A fix step was added to the milestone",
  );
  return (
    <Dialog.Root open onOpenChange={(open) => (open ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog ao-reopen-dialog">
          <Dialog.Title className="heading m-0">Request changes</Dialog.Title>
          <Dialog.Description className="body m-0 text-ink-muted">
            Say what is wrong in “{milestone.name}”. AAOP adds a fix step to this milestone; it runs
            after the merged steps, with the same checks and review, and the milestone comes back to
            you. For bigger changes, approve and use Reopen with changes when the plan is done.
          </Dialog.Description>
          <label className="label text-ink-muted" htmlFor="request-changes">
            What is wrong
          </label>
          <textarea
            id="request-changes"
            className="ao-field"
            rows={6}
            value={text}
            placeholder="For example: the date picker shows the wrong month on iPhone SE."
            onChange={(e) => setText(e.target.value)}
          />
          {send.error ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(send.error)}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Dialog.Close asChild>
              <Button variant="ghost">Cancel</Button>
            </Dialog.Close>
            <Button
              variant="primary"
              disabled={!text.trim() || send.isPending}
              onClick={() => send.mutate(text, { onSuccess: onClose })}
            >
              {send.isPending ? "Adding…" : "Add a fix step"}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function MilestoneGate({ plan, milestone }: { plan: Plan; milestone: PlanMilestone }) {
  const navigate = useApp((s) => s.navigate);
  const [requesting, setRequesting] = useState(false);
  const approve = useAction(() => approvePlanMilestone(plan.id), "Milestone approved");
  const recheck = useAction(() => recheckPlanMilestone(plan.id), "Checking the plan branch");
  const [confirm, setConfirm] = useState(false);
  const failed = milestone.checkStatus === "failed";
  const last = plan.milestones.filter((m) => !m.approvedAt).length <= 1;
  const approveLabel = last ? "Approve and finish the plan" : "Approve milestone";
  const error = approve.error ?? recheck.error;
  return (
    <div
      className="flex flex-col gap-2 rounded-md border border-line p-3"
      aria-label="Milestone gate"
      role="group"
    >
      <div className="flex flex-wrap items-center gap-2">
        <StatusBadge
          status={failed ? "failed" : "milestone_review"}
          label={failed ? "Checks failed" : "Milestone review"}
        />
        <span className="body">
          Every step of "{milestone.name}" is merged into the plan branch.
        </span>
      </div>
      {milestone.checkStatus ? (
        <p className={failed ? "small m-0 text-failed" : "small m-0 text-ink-muted"}>
          {milestone.checkNote ?? CHECK_LABEL[milestone.checkStatus]}
        </p>
      ) : null}
      <TryChecklist plan={plan} milestone={milestone} />
      {error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(error)}
        </p>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        {failed ? (
          <>
            <Button
              variant="primary"
              disabled={recheck.isPending}
              onClick={() => recheck.mutate(undefined)}
            >
              {recheck.isPending ? "Starting…" : "Re-run checks"}
            </Button>
            <Button disabled={approve.isPending} onClick={() => setConfirm(true)}>
              Approve anyway
            </Button>
          </>
        ) : (
          <Button
            variant="primary"
            disabled={approve.isPending}
            onClick={() => approve.mutate(undefined)}
          >
            {approveLabel}
          </Button>
        )}
        <Button disabled={approve.isPending} onClick={() => setRequesting(true)}>
          Request changes…
        </Button>
        {plan.integrationTaskId && milestone.checkStatus && milestone.checkStatus !== "skipped" ? (
          <Button
            size="sm"
            variant="ghost"
            onClick={() =>
              plan.integrationTaskId
                ? navigate({ name: "tasks", taskId: plan.integrationTaskId, tab: "all" })
                : undefined
            }
          >
            Open the checks
          </Button>
        ) : null}
      </div>
      {requesting ? (
        <RequestChangesDialog
          plan={plan}
          milestone={milestone}
          onClose={() => setRequesting(false)}
        />
      ) : null}
      <ConfirmDialog
        open={confirm}
        onOpenChange={setConfirm}
        title="Approve the milestone although its checks fail?"
        body="The plan branch fails the project's checks. The next milestone starts from this branch as it is."
        confirmLabel="Approve anyway"
        danger
        busy={approve.isPending}
        onConfirm={() => {
          setConfirm(false);
          approve.mutate(undefined);
        }}
      />
    </div>
  );
}

export function PlanDetail({ planId, view }: { planId: string; view?: "settings" | undefined }) {
  const plan = usePlan(planId);
  const projects = useProjects();
  const navigate = useApp((s) => s.navigate);
  const approveMilestone = useAction(() => approvePlanMilestone(planId), "Milestone approved");
  const pause = useAction(
    (paused: boolean) => setPlanPaused(planId, paused),
    (paused) => (paused ? "Plan paused" : "Plan resumed"),
  );
  const cancel = useAction(() => cancelPlan(planId), "Plan cancelled");
  const [confirmCancel, setConfirmCancel] = useState(false);
  const [reopening, setReopening] = useState(false);
  const [showReq, setShowReq] = useState(false);
  const [stepView, setStepView] = useViewChoice(planId);
  if (!plan.data) return <QueryState query={plan} what="the plan" />;
  const p = plan.data;
  if (view === "settings" && !["done", "cancelled"].includes(p.status)) {
    return <PlanSettingsPage key={p.id} plan={p} />;
  }
  const project = projects.data?.find((x) => x.id === p.projectId);
  const running = ["active", "paused", "milestone_review"].includes(p.status);
  const waiting = stepsNeedingYou(p);
  const current = p.milestones.find((m) => m.id === p.currentMilestoneId);
  const merged = p.steps.filter((s) => s.status === "merged").length;
  const error = approveMilestone.error ?? pause.error ?? cancel.error;
  const drafting = p.status === "draft" || p.status === "drafting";
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex flex-none flex-col gap-1 border-b border-line px-6 py-4">
        <div className="flex flex-wrap items-center gap-2">
          <StatusBadge status={p.status} reason={p.statusReason ?? undefined} />
          {/* The buttons wrap below a long title rather than squeeze it away. */}
          <h2 className="title m-0 min-w-[14rem] flex-1 truncate" title={p.title}>
            {p.title}
          </h2>
          {p.status === "active" || p.status === "paused" ? (
            <Button disabled={pause.isPending} onClick={() => pause.mutate(p.status === "active")}>
              {p.status === "active" ? "Pause" : "Resume"}
            </Button>
          ) : null}
          {p.status === "done" && p.provider === "claude_code" ? (
            <Button onClick={() => setReopening(true)}>Reopen with changes…</Button>
          ) : null}
          {!["done", "cancelled"].includes(p.status) ? (
            <Button onClick={() => navigate({ name: "plans", planId: p.id, view: "settings" })}>
              Settings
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
          {p.clarify?.requirements && !(drafting && inClarify(p)) ? (
            <button type="button" className="ao-link small" onClick={() => setShowReq(true)}>
              Requirements
            </button>
          ) : null}
          {p.branchName ? <span className="mono">{p.branchName}</span> : null}
          {running || p.status === "done" ? (
            <span>
              {merged}/{p.steps.length} steps merged
            </span>
          ) : null}
          <span>
            up to {p.maxParallel} at a time · {p.maxAutoRetries}{" "}
            {p.maxAutoRetries === 1 ? "retry" : "retries"} per step · reviewer{" "}
            {p.reviewEnabled ? "on" : "off"}
            {p.autoAcceptUnchecked && p.reviewEnabled ? " · auto accept" : ""}
            {p.autoMerge ? " · auto merge" : ""}
            {p.finalReview ? " · final review by you" : ""}
          </span>
        </div>
        {drafting ? <PlanStages plan={p} /> : null}
        {p.statusReason ? <p className="small m-0 text-ink-muted">{p.statusReason}</p> : null}
        {!["done", "cancelled"].includes(p.status) ? (
          <NoChecksWarning projectId={p.projectId} />
        ) : null}
        {p.status !== "cancelled" ? (
          <E2eSuggestion projectId={p.projectId} steps={p.steps} />
        ) : null}
        {error ? (
          <p role="alert" className="small m-0 text-failed">
            {describeError(error)}
          </p>
        ) : null}
      </header>

      {drafting && inClarify(p) ? <ClarifyView plan={p} /> : null}
      {drafting && !inClarify(p) ? <DraftView plan={p} /> : null}
      {drafting ? null : (
        <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-auto p-6">
          {running && (waiting.length > 0 || p.status === "milestone_review") ? (
            <section className="ao-card" aria-label="Needs you" style={{ gap: "var(--space-3)" }}>
              <SectionHead
                title="Needs you"
                meta={waiting.length ? `${waiting.length} step(s)` : undefined}
              />
              {p.status === "milestone_review" && current ? (
                <MilestoneGate plan={p} milestone={current} />
              ) : null}
              {waiting.map((s) => (
                <NeedsYouCard key={s.id} plan={p} step={s} />
              ))}
            </section>
          ) : null}

          {p.status === "done" && p.branchName ? (
            <p className="body m-0">
              Everything is on <span className="mono">{p.branchName}</span>. Merging it into your
              main branch is up to you.
            </p>
          ) : null}

          <div className="flex items-center gap-2">
            <ViewToggle view={stepView} onChange={setStepView} />
          </div>
          {stepView === "graph" ? (
            <PlanGraph
              plan={p}
              onOpen={(s) =>
                s.taskId ? navigate({ name: "tasks", taskId: s.taskId, tab: "all" }) : undefined
              }
            />
          ) : (
            <StepList plan={p} />
          )}
        </div>
      )}

      <ReopenDialog plan={p} open={reopening} onOpenChange={setReopening} />
      <RequirementsDialog
        text={p.clarify?.requirements ?? ""}
        open={showReq}
        onOpenChange={setShowReq}
      />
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
