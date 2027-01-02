import { useState } from "react";
import { CollapseButton, ResizablePane } from "../../components/aaop/ResizablePane";
import { useApp } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { Spacer, Title } from "../../components/aaop/Layout";
import { StatusBadge, StatusIcon } from "../../components/aaop/Status";
import type { PlanDetail as Plan } from "../../lib/api";
import { usePlans } from "../../lib/queries";
import { NewPlanDialog } from "./NewPlanDialog";
import { PlanDetail, stepsNeedingYou } from "./PlanDetail";

/** One plan in the folded list: its state icon, a dot when it needs you. */
function RailPlan({ plan, selected }: { plan: Plan; selected: boolean }) {
  const navigate = useApp((s) => s.navigate);
  const merged = plan.steps.filter((s) => s.status === "merged").length;
  const waiting = stepsNeedingYou(plan).length + (plan.status === "milestone_review" ? 1 : 0);
  const name = `${plan.title} · ${plan.steps.length ? `${merged}/${plan.steps.length}` : "no steps"}${waiting ? ` · ${waiting} need you` : ""}`;
  return (
    <button
      type="button"
      className="ao-rail-button"
      aria-label={name}
      title={name}
      aria-current={selected ? "true" : undefined}
      onClick={() => navigate({ name: "plans", planId: plan.id })}
    >
      <StatusIcon status={plan.status} size={15} />
      {waiting ? <span className="ao-rail-dot" aria-hidden /> : null}
    </button>
  );
}

function PlanRow({ plan, selected }: { plan: Plan; selected: boolean }) {
  const navigate = useApp((s) => s.navigate);
  const merged = plan.steps.filter((s) => s.status === "merged").length;
  const waiting = stepsNeedingYou(plan).length + (plan.status === "milestone_review" ? 1 : 0);
  return (
    <button
      type="button"
      className="flex w-full items-center gap-2 border-b border-line px-4 py-2.5 text-left hover:bg-bg-200 aria-[current=true]:bg-bg-200"
      aria-current={selected ? "true" : undefined}
      onClick={() => navigate({ name: "plans", planId: plan.id })}
    >
      <StatusBadge status={plan.status} iconOnly reason={plan.statusReason ?? undefined} />
      <span className="body min-w-0 flex-1 truncate">{plan.title}</span>
      {waiting ? (
        <span className="ao-counter" aria-label={`${waiting} need you`}>
          {waiting}
        </span>
      ) : null}
      <span className="small text-ink-faint">
        {plan.steps.length ? `${merged}/${plan.steps.length}` : "no steps"}
      </span>
    </button>
  );
}

export function PlansPage({
  planId,
  view,
}: {
  planId: string | undefined;
  view?: "settings" | undefined;
}) {
  const plans = usePlans();
  const [creating, setCreating] = useState(false);
  const all = plans.data ?? [];
  const selected = planId ?? all[0]?.id;
  return (
    <div className="flex min-h-0 flex-1">
      <ResizablePane
        storageKey="plans"
        defaultWidth={380}
        max={720}
        label="Plan list"
        className="border-r border-line bg-bg-100"
        collapsible={{
          rail: (
            <>
              <button
                type="button"
                className="ao-rail-button"
                aria-label="New plan"
                title="New plan"
                onClick={() => setCreating(true)}
              >
                <svg width={14} height={14} viewBox="0 0 14 14" aria-hidden="true">
                  <path
                    d="M7 2.5v9M2.5 7h9"
                    stroke="currentColor"
                    strokeWidth={1.5}
                    strokeLinecap="round"
                  />
                </svg>
              </button>
              <span className="ao-rail-sep" aria-hidden />
              {all.map((p) => (
                <RailPlan key={p.id} plan={p} selected={p.id === selected} />
              ))}
            </>
          ),
        }}
      >
        {({ collapse }) => (
          <>
            <header className="flex h-12 flex-none items-center gap-2 border-b border-line px-4">
              <Title>Plans</Title>
              <Spacer />
              <Button variant="primary" onClick={() => setCreating(true)}>
                New plan
              </Button>
              <CollapseButton label="Plan list" onClick={collapse} />
            </header>
            <div className="min-h-0 flex-1 overflow-auto">
              <QueryState query={plans} what="plans" />
              {plans.data && all.length === 0 ? (
                <EmptyState
                  title="No plans yet"
                  body="A plan turns your documents or a description into milestones and steps that agents build one task at a time, with you approving each merge. It can start a brand-new project too."
                  action={
                    <Button variant="primary" onClick={() => setCreating(true)}>
                      New plan
                    </Button>
                  }
                />
              ) : null}
              {all.map((p) => (
                <PlanRow key={p.id} plan={p} selected={p.id === selected} />
              ))}
            </div>
          </>
        )}
      </ResizablePane>
      <section aria-label="Plan" className="flex min-h-0 min-w-0 flex-1 flex-col">
        {selected ? <PlanDetail planId={selected} view={view} /> : null}
      </section>
      <NewPlanDialog open={creating} onOpenChange={setCreating} />
    </div>
  );
}
