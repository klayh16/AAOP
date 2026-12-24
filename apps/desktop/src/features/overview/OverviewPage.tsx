import { useMutation, useQueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "../../app/store";
import { Button, Kbd } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { ListBox, PageHeader, SectionHead, Spacer, Title } from "../../components/aaop/Layout";
import { SessionRow, TaskRow } from "../../components/aaop/Rows";
import { StatusBadge } from "../../components/aaop/Status";
import { TimelineBox } from "../../components/aaop/Timeline";
import {
  addProject,
  describeError,
  type ApprovalListItem,
  type DashboardSummary,
} from "../../lib/api";
import { ApprovalCard } from "../../components/aaop/ApprovalCard";
import { AddRuleDialog } from "../approvals/AddRuleDialog";
import { DenyDialog } from "../approvals/DenyDialog";
import { useDecide } from "../approvals/useDecide";
import { useState } from "react";
import { plural } from "../../lib/format";
import { useDashboard } from "../../lib/queries";
import { ATTENTION_TASK_STATUSES, includes } from "../../lib/status";

export function OverviewPage() {
  const dashboard = useDashboard();
  const navigate = useApp((s) => s.navigate);
  const data = dashboard.data;
  const providerReady = data?.providers.some((p) => p.availability === "available") ?? false;
  const firstRun = data !== undefined && (!providerReady || data.projectCount === 0);

  return (
    <>
      <PageHeader>
        <Title>{firstRun ? "Set up AAOP" : "Overview"}</Title>
        {data && !firstRun ? <Summary data={data} /> : null}
        {firstRun ? (
          <span className="small text-ink-muted">Everything stays on this Mac.</span>
        ) : null}
        <Spacer />
        <button
          type="button"
          className="ao-btn ao-btn-ghost ao-btn-sm"
          onClick={() => useApp.getState().setPaletteOpen(true)}
        >
          <Kbd>⌘K</Kbd>
        </button>
        <Button
          variant="primary"
          kbd="C"
          onClick={() => navigate({ name: "task-new" })}
          disabled={firstRun}
        >
          Create task
        </Button>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-auto">
        <div className="flex max-w-[1180px] flex-col gap-6 p-6">
          <QueryState query={dashboard} what="the overview" />
          {data ? firstRun ? <FirstRun data={data} /> : <Dashboard data={data} /> : null}
        </div>
      </div>
    </>
  );
}

/** Header counts; each one opens the matching filtered list (TDS §13.2). */
function Summary({ data }: { data: DashboardSummary }) {
  const navigate = useApp((s) => s.navigate);
  const running = data.activeSessions.length;
  const failed = data.attentionSessions.length;
  const attention = data.activeTasks.filter((t) =>
    includes(ATTENTION_TASK_STATUSES, t.status),
  ).length;
  const parts: { text: string; go: () => void }[] = [
    {
      text: `${plural(running, "session")} running`,
      go: () => navigate({ name: "sessions", tab: "active" }),
    },
    {
      text: `${attention} ${attention === 1 ? "task needs" : "tasks need"} attention`,
      go: () => navigate({ name: "tasks", tab: "attention" }),
    },
  ];
  if (failed > 0) {
    parts.push({
      text: `${plural(failed, "session")} failed or unknown`,
      go: () => navigate({ name: "sessions", tab: "attention" }),
    });
  }
  return (
    <span className="small flex gap-2 text-ink-muted">
      {parts.map((p, i) => (
        <span key={p.text}>
          {i > 0 ? "· " : ""}
          <button type="button" className="ao-link" style={{ fontSize: 12 }} onClick={p.go}>
            {p.text}
          </button>
        </span>
      ))}
    </span>
  );
}

function Dashboard({ data }: { data: DashboardSummary }) {
  const navigate = useApp((s) => s.navigate);
  const attentionTasks = data.activeTasks.filter((t) =>
    includes(ATTENTION_TASK_STATUSES, t.status),
  );
  // A task's own session already shows through the task row; list (and count) only the rest.
  const attentionSessions = data.attentionSessions.filter((s) => !s.taskId);
  const reasons = attentionTasks.filter((t) => t.statusReason).slice(0, 3);
  return (
    <>
      {data.pendingApprovals.length > 0 ? <WaitingForYou data={data} /> : null}
      <section className="flex min-w-0 flex-col gap-2">
        <SectionHead title="Active sessions" meta={data.activeSessions.length}>
          <button
            type="button"
            className="ao-link"
            onClick={() => navigate({ name: "sessions", tab: "all" })}
          >
            Agent sessions
          </button>
        </SectionHead>
        {data.activeSessions.length === 0 ? (
          <EmptyState
            title="No session is running"
            body="Launch a task to start Claude Code in its own worktree."
            action={
              <Button onClick={() => navigate({ name: "tasks", tab: "active" })}>Open tasks</Button>
            }
          />
        ) : (
          <ListBox label="Active sessions">
            {data.activeSessions.map((s) => (
              <SessionRow
                key={s.id}
                session={s}
                onOpen={() => navigate({ name: "sessions", sessionId: s.id, tab: "active" })}
              />
            ))}
          </ListBox>
        )}
      </section>

      <div className="grid grid-cols-1 gap-6 xl:grid-cols-2">
        <section className="flex min-w-0 flex-col gap-2">
          <SectionHead
            title="Needs attention"
            meta={attentionTasks.length + attentionSessions.length}
          >
            <button
              type="button"
              className="ao-link"
              onClick={() => navigate({ name: "tasks", tab: "attention" })}
            >
              Tasks
            </button>
          </SectionHead>
          {attentionTasks.length === 0 && attentionSessions.length === 0 ? (
            <EmptyState
              title="Nothing needs you"
              body="Failed, blocked, stalled and unverified work shows up here."
            />
          ) : (
            <ListBox label="Needs attention">
              {attentionTasks.map((t) => (
                <TaskRow
                  key={t.id}
                  task={t}
                  onOpen={() => navigate({ name: "tasks", taskId: t.id, tab: "attention" })}
                />
              ))}
              {attentionSessions.map((s) => (
                <SessionRow
                  key={s.id}
                  session={s}
                  onOpen={() => navigate({ name: "sessions", sessionId: s.id, tab: "attention" })}
                />
              ))}
            </ListBox>
          )}
          {reasons.length > 0 ? (
            <p className="small m-0 text-ink-faint">
              {reasons.map((t) => `${t.title}: ${t.statusReason ?? ""}`).join(" · ")}
            </p>
          ) : null}
        </section>
        <section className="flex min-w-0 flex-col gap-2">
          <SectionHead title="Recent activity">
            <button
              type="button"
              className="ao-link"
              onClick={() => navigate({ name: "activity" })}
            >
              Activity
            </button>
          </SectionHead>
          {data.recentEvents.length === 0 ? (
            <EmptyState title="No activity yet" />
          ) : (
            <TimelineBox events={data.recentEvents.slice(0, 8)} newestFirst />
          )}
        </section>
      </div>

      <Providers data={data} />
    </>
  );
}

/** Pending permission requests come first and are the most prominent (TDS §13.2). */
function WaitingForYou({ data }: { data: DashboardSummary }) {
  const navigate = useApp((s) => s.navigate);
  const decide = useDecide();
  const [denying, setDenying] = useState<ApprovalListItem | null>(null);
  const [addingRule, setAddingRule] = useState<ApprovalListItem | null>(null);
  return (
    <section className="flex flex-col gap-3" aria-label="Waiting for you">
      <SectionHead
        title="Waiting for you"
        meta="Agents are paused until you decide. Unanswered requests are denied when the timer ends."
      >
        <button type="button" className="ao-link" onClick={() => navigate({ name: "approvals" })}>
          All approvals
        </button>
      </SectionHead>
      {decide.isError ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(decide.error)}
        </p>
      ) : null}
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
        {data.pendingApprovals.slice(0, 4).map((a) => (
          <ApprovalCard
            key={a.id}
            approval={a}
            busy={decide.isPending}
            onAllow={() => decide.mutate({ id: a.id, choice: "allow" })}
            onAllowSession={() => decide.mutate({ id: a.id, choice: "allow", scope: "session" })}
            onDeny={() => setDenying(a)}
            onAddRule={() => setAddingRule(a)}
            onOpenTask={
              a.taskId
                ? () => navigate({ name: "tasks", taskId: a.taskId ?? "", tab: "all" })
                : undefined
            }
          />
        ))}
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
    </section>
  );
}

function Providers({ data }: { data: DashboardSummary }) {
  const navigate = useApp((s) => s.navigate);
  return (
    <section
      aria-label="Providers"
      className="flex flex-wrap items-center gap-4 rounded-lg border border-line bg-bg-100 px-4 py-3"
    >
      <h2 className="heading m-0">Providers</h2>
      {data.providers.map((p) => (
        <div key={p.id} className="flex items-center gap-2">
          <StatusBadge
            status={p.availability === "available" ? "available" : "unknown"}
            label={p.availability === "available" ? "Available" : "Unavailable"}
            reason={p.capabilities.problem}
            plain
          />
          <span className="body-strong">Claude Code</span>
          <span className="mono-small text-ink-faint">{p.version ?? ""}</span>
        </div>
      ))}
      <Spacer />
      <button type="button" className="ao-link" onClick={() => navigate({ name: "settings" })}>
        Provider settings
      </button>
    </section>
  );
}

/** First run: find Claude Code, add a project, then create a task (design: FirstRun). */
function FirstRun({ data }: { data: DashboardSummary }) {
  const navigate = useApp((s) => s.navigate);
  const client = useQueryClient();
  const providerReady = data.providers.some((p) => p.availability === "available");
  const add = useMutation({
    meta: { success: (data) => (data ? "Project added" : null) },
    mutationFn: async () => {
      const dir = await open({
        directory: true,
        multiple: false,
        title: "Choose a project folder",
      });
      if (typeof dir !== "string") return null;
      return addProject(dir);
    },
    onSuccess: () => void client.invalidateQueries(),
  });
  return (
    <section aria-label="Setup steps" className="flex max-w-[640px] flex-col gap-4">
      <Step n={1} title="Find Claude Code" done={providerReady} />
      {providerReady ? (
        <p className="small m-0 text-ink-muted">
          Claude Code {data.providers.find((p) => p.availability === "available")?.version} is
          available.
        </p>
      ) : (
        <EmptyState
          kind="error"
          title="Claude Code not found"
          body="AAOP looked in ~/.local/bin, Homebrew and PATH. Apps opened from the Dock get a shorter PATH than your terminal, so choose the executable if it is installed somewhere else."
          action={
            <Button variant="primary" onClick={() => navigate({ name: "settings" })}>
              Choose executable…
            </Button>
          }
        />
      )}
      <Step n={2} title="Add a project" done={data.projectCount > 0} />
      {data.projectCount > 0 ? null : (
        <EmptyState
          title="No projects yet"
          body="A project is a folder on this Mac, usually a Git repository. Tasks in a Git project each get their own worktree, so agents never edit the same files."
          action={
            <>
              <Button onClick={() => add.mutate()} disabled={add.isPending}>
                Add project folder…
              </Button>
              {add.isError ? (
                <span className="small text-failed">{describeError(add.error)}</span>
              ) : null}
            </>
          }
        />
      )}
      <Step
        n={3}
        title="Create your first task"
        done={false}
        muted={!providerReady || data.projectCount === 0}
      />
    </section>
  );
}

function Step({
  n,
  title,
  done,
  muted = false,
}: {
  n: number;
  title: string;
  done: boolean;
  muted?: boolean;
}) {
  return (
    <div className="mt-2 flex items-center gap-2">
      <span className="mono-small text-ink-faint">{n}</span>
      <h2 className={muted ? "heading m-0 text-ink-muted" : "heading m-0"}>{title}</h2>
      {done ? <StatusBadge status="passed" label="Done" plain /> : null}
      {muted ? <span className="small text-ink-faint">Available after steps 1 and 2</span> : null}
    </div>
  );
}
