import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { StatusBadge } from "../../components/aaop/Status";
import type { PlanDetail, PlanStep } from "../../lib/api";
import { blockers } from "./graphLayout";
import { NeedsYouCard, OpenTask, ReviewPanel, stepsNeedingYou } from "./PlanDetail";

const CHECK: Record<string, string> = { test: "Test", review: "Reviewer", you: "You" };

/** One step of the graph in full, with what the user can do about it. */
export function StepDetailPanel({
  plan,
  step,
  onClose,
  onSelect,
  onEditInList,
}: {
  plan: PlanDetail;
  step: PlanStep;
  onClose: () => void;
  onSelect: (stepId: string) => void;
  onEditInList?: ((step: PlanStep) => void) | undefined;
}) {
  const [more, setMore] = useState(false);
  const byKey = new Map(plan.steps.map((s) => [s.key, s]));
  const deps = step.dependsOn.map((k) => byKey.get(k)).filter((s): s is PlanStep => Boolean(s));
  const dependents = plan.steps.filter((s) => s.dependsOn.includes(step.key));
  const milestone = plan.milestones.find((m) => m.id === step.milestoneId);
  const waiting = blockers(plan, step.id);
  const needsYou = stepsNeedingYou(plan).some((s) => s.id === step.id);
  const long = step.objective.length > 320;
  const StepLink = ({ s }: { s: PlanStep }) => (
    <li>
      <button type="button" className="ao-graph-link" onClick={() => onSelect(s.id)}>
        <StatusBadge status={s.status} iconOnly />
        <span className="mono small">{s.key}</span>
        <span className="small truncate">{s.title}</span>
      </button>
    </li>
  );
  return (
    <aside className="ao-step-panel" aria-label={`Step ${step.key} details`}>
      <header className="flex items-start gap-2">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <div className="flex flex-wrap items-center gap-2">
            <StatusBadge status={step.status} />
            <span className="mono small text-ink-faint">{step.key}</span>
          </div>
          <h3 className="heading m-0">{step.title}</h3>
          <span className="small text-ink-muted">
            {milestone ? `${plan.milestones.indexOf(milestone) + 1}. ${milestone.name}` : null}
          </span>
        </div>
        <Button size="sm" variant="ghost" aria-label="Close details" onClick={onClose}>
          ✕
        </Button>
      </header>

      {/* The card for a step that needs you carries its own reason and retries. */}
      {step.statusReason && !needsYou ? (
        <p className="small m-0 text-ink-muted">{step.statusReason}</p>
      ) : null}
      {step.autoRetriesUsed > 0 && !needsYou ? (
        <p className="small m-0 text-ink-muted">
          Retried {step.autoRetriesUsed} of {plan.maxAutoRetries} times automatically.
        </p>
      ) : null}

      {needsYou ? <NeedsYouCard plan={plan} step={step} /> : null}
      <div className="flex flex-wrap gap-2">
        <OpenTask taskId={step.taskId} />
        {onEditInList ? (
          <Button size="sm" onClick={() => onEditInList(step)}>
            Edit in list
          </Button>
        ) : null}
      </div>

      {waiting.ids.size > 0 ? (
        <section className="flex flex-col gap-1">
          <span className="label text-ink-muted">Waiting for</span>
          <p className="small m-0">{waiting.reason}</p>
        </section>
      ) : null}

      <section className="flex flex-col gap-1">
        <span className="label text-ink-muted">Objective</span>
        <p className="small m-0 whitespace-pre-wrap">
          {long && !more ? `${step.objective.slice(0, 320)}…` : step.objective}
        </p>
        {long ? (
          <button type="button" className="ao-link small self-start" onClick={() => setMore(!more)}>
            {more ? "Show less" : "Show more"}
          </button>
        ) : null}
      </section>

      {step.acceptanceCriteria.length > 0 ? (
        <section className="flex flex-col gap-1">
          <span className="label text-ink-muted">Acceptance criteria</span>
          <ul className="m-0 flex flex-col gap-1 pl-4">
            {step.acceptanceCriteria.map((c, i) => (
              <li key={i} className="small">
                {c.text} <span className="text-ink-faint">· {CHECK[c.check] ?? c.check}</span>
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {deps.length > 0 ? (
        <section className="flex flex-col gap-1">
          <span className="label text-ink-muted">Depends on · {deps.length}</span>
          <ul className="m-0 flex list-none flex-col gap-0.5 p-0">
            {deps.map((s) => (
              <StepLink key={s.id} s={s} />
            ))}
          </ul>
        </section>
      ) : null}
      {dependents.length > 0 ? (
        <section className="flex flex-col gap-1">
          <span className="label text-ink-muted">Needed by · {dependents.length}</span>
          <ul className="m-0 flex list-none flex-col gap-0.5 p-0">
            {dependents.map((s) => (
              <StepLink key={s.id} s={s} />
            ))}
          </ul>
        </section>
      ) : null}

      {step.review && !needsYou ? <ReviewPanel review={step.review} /> : null}
    </aside>
  );
}
