import { useEffect, useMemo, useState } from "react";
import { useApp } from "../../app/store";
import { ApprovalCard } from "../../components/aaop/ApprovalCard";
import { Segmented } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { PageHeader, Spacer, Title } from "../../components/aaop/Layout";
import { describeError, type ApprovalListItem, type ApprovalStatus } from "../../lib/api";
import { useApprovalPage, useApprovals } from "../../lib/queries";
import { Pager } from "../../components/aaop/Pager";
import { AddRuleDialog } from "./AddRuleDialog";
import { DenyDialog } from "./DenyDialog";
import { useDecide } from "./useDecide";

type Tab = "pending" | "today" | "auto" | "all";

function startOfToday(): string {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  return d.toISOString();
}

/** Denials the agent never had a person answer (timeout, AAOP closed) come first. */
/** Decided requests per page: cards are tall, so pages stay short. */
export const DECIDED_PAGE = 20;

export function sortDecided(items: ApprovalListItem[]): ApprovalListItem[] {
  const unanswered = (a: ApprovalListItem) =>
    a.decisionSource === "timeout" || a.decisionSource === "app_unavailable";
  return [...items].sort(
    (a, b) =>
      Number(unanswered(b)) - Number(unanswered(a)) || b.requestedAt.localeCompare(a.requestedAt),
  );
}

function isTyping(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName))
  );
}

export function ApprovalsPage() {
  const navigate = useApp((s) => s.navigate);
  const [tab, setTab] = useState<Tab>("pending");
  const since = useMemo(() => startOfToday(), []);
  const pendingQuery = useApprovals({ statuses: ["pending"] });
  const [page, setPage] = useState(0);
  const decidedStatuses: ApprovalStatus[] = ["approved", "rejected", "expired", "cancelled"];
  const decidedQuery = useApprovalPage(
    tab === "all"
      ? { statuses: decidedStatuses }
      : tab === "auto"
        ? { statuses: ["approved"], decisionSources: ["auto"] }
        : { since, statuses: decidedStatuses },
    page,
    DECIDED_PAGE,
  );
  const pending = pendingQuery.data ?? [];
  const decided = sortDecided(decidedQuery.data?.items ?? []);
  const decidedTotal = decidedQuery.data?.total ?? 0;
  const [cursor, setCursor] = useState(0);
  const [denying, setDenying] = useState<ApprovalListItem | null>(null);
  const [addingRule, setAddingRule] = useState<ApprovalListItem | null>(null);
  const decide = useDecide();
  const selected = pending[Math.min(cursor, Math.max(0, pending.length - 1))];

  // J/K move, A allow once, ⇧A allow for the session, D deny (design: Approvals).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        isTyping(e.target) ||
        e.metaKey ||
        e.ctrlKey ||
        e.altKey ||
        denying ||
        addingRule ||
        !selected
      )
        return;
      const key = e.key.toLowerCase();
      if (key === "j") setCursor((c) => Math.min(c + 1, pending.length - 1));
      else if (key === "k") setCursor((c) => Math.max(c - 1, 0));
      else if (key === "a")
        decide.mutate({ id: selected.id, choice: "allow", scope: e.shiftKey ? "session" : "once" });
      else if (key === "d") setDenying(selected);
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selected, pending.length, denying, addingRule, decide]);

  const showPending = tab === "pending" || tab === "all";
  return (
    <>
      <PageHeader>
        <Title>Approvals</Title>
        <Segmented
          label="Filter"
          value={tab}
          onChange={(t) => {
            setTab(t);
            setPage(0);
          }}
          options={[
            { value: "pending", label: `Pending · ${pending.length}` },
            { value: "today", label: "Decided today" },
            { value: "auto", label: "Auto" },
            { value: "all", label: "All" },
          ]}
        />
        <Spacer />
        <span className="small text-ink-faint">
          J / K to move · A allow · ⇧A allow for session · D deny
        </span>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-auto">
        <div
          className="grid items-start gap-6 p-6"
          style={{ gridTemplateColumns: "minmax(0,1fr) 340px" }}
        >
          <div className="flex min-w-0 flex-col gap-4">
            {decide.isError ? (
              <p role="alert" className="small m-0 text-failed">
                {describeError(decide.error)}
              </p>
            ) : null}
            {showPending ? (
              <>
                <QueryState query={pendingQuery} what="approvals" />
                {pendingQuery.data && pending.length === 0 && tab === "pending" ? (
                  <EmptyState
                    title="Nothing is waiting for you"
                    body="When an agent wants to use a tool that is not on its task's allow list, the request appears here and the agent pauses until you decide."
                  />
                ) : null}
                {pending.map((a) => (
                  <ApprovalCard
                    key={a.id}
                    approval={a}
                    selected={a.id === selected?.id && pending.length > 1}
                    busy={decide.isPending}
                    onAllow={() => decide.mutate({ id: a.id, choice: "allow" })}
                    onAllowSession={() =>
                      decide.mutate({ id: a.id, choice: "allow", scope: "session" })
                    }
                    onDeny={() => setDenying(a)}
                    onAddRule={() => setAddingRule(a)}
                    onOpenTask={
                      a.taskId
                        ? () => navigate({ name: "tasks", taskId: a.taskId ?? "", tab: "all" })
                        : undefined
                    }
                  />
                ))}
              </>
            ) : null}
            {tab !== "pending" ? (
              <>
                <div className="mt-2 flex items-center gap-2">
                  <h2 className="heading m-0">
                    {tab === "today"
                      ? "Decided today"
                      : tab === "auto"
                        ? "Allowed automatically"
                        : "Decided"}
                  </h2>
                  <span className="small text-ink-faint">
                    Newest first; on each page, denials nobody answered come first.
                  </span>
                </div>
                <QueryState query={decidedQuery} what="decisions" />
                <Pager
                  page={page}
                  pageSize={DECIDED_PAGE}
                  total={decidedTotal}
                  onPage={setPage}
                  newer="Newer"
                  older="Older"
                />
                {decidedQuery.data && decided.length === 0 ? (
                  <p className="small m-0 text-ink-faint">None yet.</p>
                ) : null}
                {decided.map((a) => (
                  <ApprovalCard
                    key={a.id}
                    approval={a}
                    onOpenTask={
                      a.taskId
                        ? () => navigate({ name: "tasks", taskId: a.taskId ?? "", tab: "all" })
                        : undefined
                    }
                  />
                ))}
                <Pager
                  page={page}
                  pageSize={DECIDED_PAGE}
                  total={decidedTotal}
                  onPage={setPage}
                  newer="Newer"
                  older="Older"
                />
              </>
            ) : null}
          </div>
          <aside className="sticky top-6 flex flex-col gap-4">
            <section className="ao-card" style={{ gap: "var(--space-2)" }}>
              <h2 className="heading m-0">How approvals work</h2>
              <ul className="small m-0 flex list-disc flex-col gap-1 pl-[18px] text-ink-muted">
                <li>
                  Only tool calls outside the task&apos;s allow list reach you. Claude Code approves
                  read-only commands itself.
                </li>
                <li>
                  Allow once applies to this call. Allow for session applies to the same tool until
                  the session ends, and is recorded.
                </li>
                <li>
                  If AAOP is closed or the timer ends, the request is denied. Nothing waits for you
                  forever.
                </li>
              </ul>
            </section>
          </aside>
        </div>
      </div>
      <AddRuleDialog
        approval={addingRule}
        onOpenChange={(o) => {
          if (!o) setAddingRule(null);
        }}
        onAllow={(a) => decide.mutate({ id: a.id, choice: "allow" })}
      />
      <DenyDialog
        tool={denying?.toolName ?? "tool"}
        open={denying !== null}
        busy={decide.isPending}
        onOpenChange={(o) => {
          if (!o) setDenying(null);
        }}
        onDeny={(message) => {
          if (!denying) return;
          decide.mutate(
            { id: denying.id, choice: "deny", message: message.trim() || null },
            { onSuccess: () => setDenying(null) },
          );
        }}
      />
    </>
  );
}
