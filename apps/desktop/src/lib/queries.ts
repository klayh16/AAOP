import { useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import {
  getApprovalPage,
  getDashboard,
  getSession,
  getSessionEvents,
  getTask,
  getTaskDiff,
  getTaskEvents,
  getWorktreeSetup,
  getObservationDiagnostics,
  listCheckpoints,
  getObservationStatus,
  getVerification,
  listApprovals,
  listVerificationCommands,
  listEvents,
  listProjects,
  listProviders,
  listSessions,
  listTasks,
  onAgentEvent,
  onApprovalUpdated,
  onVerificationUpdated,
  onSessionUpdated,
  onTaskUpdated,
  onPlanUpdated,
  listPlans,
  getSessionEventsPage,
  type TimelineQuery,
  getPlan,
  type ApprovalFilter,
  type EventFilter,
  type SessionFilter,
  type TaskFilter,
} from "./api";

/** Query keys. Live events invalidate by prefix. */
export const keys = {
  dashboard: ["dashboard"] as const,
  projects: ["projects"] as const,
  providers: ["providers"] as const,
  tasks: (filter: TaskFilter = {}) => ["tasks", filter] as const,
  task: (id: string) => ["task", id] as const,
  taskEvents: (id: string) => ["task-events", id] as const,
  taskDiff: (id: string) => ["task-diff", id] as const,
  sessions: (filter: SessionFilter = {}) => ["sessions", filter] as const,
  session: (id: string) => ["session", id] as const,
  sessionEvents: (id: string) => ["session-events", id] as const,
  events: (filter: EventFilter = {}) => ["events", filter] as const,
  worktreeSetup: (projectId: string) => ["worktree-setup", projectId] as const,
  approvals: (filter: ApprovalFilter = {}) => ["approvals", filter] as const,
  verification: (taskId: string) => ["verification", taskId] as const,
  observation: (projectId: string) => ["observation", projectId] as const,
  checkpoints: (taskId: string) => ["checkpoints", taskId] as const,
  presets: (projectId: string) => ["presets", projectId] as const,
  plans: ["plans"] as const,
  plan: (id: string) => ["plan", id] as const,
};

export const usePlans = () => useQuery({ queryKey: keys.plans, queryFn: listPlans });
export const usePlan = (id: string | undefined) =>
  useQuery({ queryKey: keys.plan(id ?? ""), queryFn: () => getPlan(id ?? ""), enabled: !!id });
export const useDashboard = () => useQuery({ queryKey: keys.dashboard, queryFn: getDashboard });
export const useProjects = () =>
  useQuery({ queryKey: keys.projects, queryFn: () => listProjects() });
export const useProviders = () => useQuery({ queryKey: keys.providers, queryFn: listProviders });
export const useTasks = (filter: TaskFilter = {}) =>
  useQuery({ queryKey: keys.tasks(filter), queryFn: () => listTasks(filter) });
export const useTask = (id: string | undefined) =>
  useQuery({
    queryKey: keys.task(id ?? ""),
    queryFn: () => getTask(id ?? ""),
    enabled: Boolean(id),
  });
export const useTaskEvents = (id: string) =>
  useQuery({ queryKey: keys.taskEvents(id), queryFn: () => getTaskEvents(id) });
export const useSessions = (filter: SessionFilter = {}, limit?: number) =>
  useQuery({
    queryKey: [...keys.sessions(filter), limit ?? null] as const,
    queryFn: () => listSessions(filter, limit),
  });
export const useSession = (id: string | undefined) =>
  useQuery({
    queryKey: keys.session(id ?? ""),
    queryFn: () => getSession(id ?? ""),
    enabled: Boolean(id),
  });
/** A timeline page; its key starts with the session's events key, so live events refresh it. */
export const useApprovalPage = (filter: ApprovalFilter, page: number, pageSize: number) =>
  useQuery({
    queryKey: [...keys.approvals(filter), "page", page, pageSize] as const,
    queryFn: () => getApprovalPage(filter, page * pageSize, pageSize),
    placeholderData: (previous) => previous,
  });
export const useSessionEventsPage = (
  id: string,
  filter: TimelineQuery,
  page: number,
  pageSize: number,
) =>
  useQuery({
    queryKey: [...keys.sessionEvents(id), "page", filter, page, pageSize] as const,
    queryFn: () => getSessionEventsPage(id, filter, page * pageSize, pageSize),
    placeholderData: (previous) => previous,
  });
export const useSessionEvents = (id: string) =>
  useQuery({ queryKey: keys.sessionEvents(id), queryFn: () => getSessionEvents(id, 0, 2000) });
export const useActivity = (filter: EventFilter) =>
  useQuery({ queryKey: keys.events(filter), queryFn: () => listEvents(filter, null, 300) });
export const useApprovals = (filter: ApprovalFilter = {}) =>
  useQuery({ queryKey: keys.approvals(filter), queryFn: () => listApprovals(filter) });
/** `watch` re-reads the current fingerprint while the panel is open: files change without events. */
export const useVerification = (taskId: string, watch = false) =>
  useQuery({
    queryKey: keys.verification(taskId),
    queryFn: () => getVerification(taskId),
    ...(watch ? { refetchInterval: 5000, refetchOnMount: "always" as const } : {}),
  });
export const useCheckpoints = (taskId: string) =>
  useQuery({ queryKey: keys.checkpoints(taskId), queryFn: () => listCheckpoints(taskId) });
export const useObservationStatus = (projectId: string) =>
  useQuery({
    queryKey: keys.observation(projectId),
    queryFn: () => getObservationStatus(projectId),
    // The settings file can be edited outside AAOP.
    refetchOnMount: "always",
  });
export const useObservationDiagnostics = () =>
  useQuery({ queryKey: ["observation-diagnostics"], queryFn: getObservationDiagnostics });
export const usePresets = (projectId: string) =>
  useQuery({
    queryKey: keys.presets(projectId),
    queryFn: () => listVerificationCommands(projectId),
  });
export const useWorktreeSetup = (projectId: string) =>
  useQuery({ queryKey: keys.worktreeSetup(projectId), queryFn: () => getWorktreeSetup(projectId) });
export const useTaskDiff = (id: string, enabled: boolean) =>
  useQuery({ queryKey: keys.taskDiff(id), queryFn: () => getTaskDiff(id), enabled, retry: false });

/**
 * Keeps every screen current without manual refresh (TDS §19 M3): runtime events invalidate the
 * queries they affect. Bursts are coalesced so a fast agent cannot cause a render storm.
 */
export function useLiveUpdates(): void {
  const client = useQueryClient();
  useEffect(() => subscribeLiveUpdates(client), [client]);
}

export function subscribeLiveUpdates(client: QueryClient, delayMs = 150): () => void {
  const pending = new Set<string>();
  let timer: ReturnType<typeof setTimeout> | null = null;
  const flush = () => {
    timer = null;
    for (const key of pending) {
      void client.invalidateQueries({ queryKey: JSON.parse(key) as unknown[] });
    }
    pending.clear();
  };
  const mark = (...queryKeys: (readonly unknown[])[]) => {
    for (const k of queryKeys) pending.add(JSON.stringify(k));
    timer ??= setTimeout(flush, delayMs);
  };

  const subscriptions = [
    onSessionUpdated((session) => {
      mark(["sessions"], keys.session(session.id), ["dashboard"], ["tasks"], ["task"]);
    }),
    onAgentEvent((event) => {
      mark(["events"], ["dashboard"]);
      if (event.sessionId) mark(keys.sessionEvents(event.sessionId), keys.session(event.sessionId));
    }),
    onApprovalUpdated((approval) => {
      mark(["approvals"], ["dashboard"], ["sessions"], ["tasks"], ["task"]);
      if (approval.sessionId)
        mark(keys.session(approval.sessionId), keys.sessionEvents(approval.sessionId));
    }),
    onVerificationUpdated((taskId) => {
      mark(
        keys.verification(taskId),
        keys.task(taskId),
        ["tasks"],
        ["events"],
        ["presets"],
        ["dashboard"],
      );
    }),
    onPlanUpdated((planId) => {
      mark(["plans"], keys.plan(planId), ["tasks"], ["dashboard"]);
    }),
    onTaskUpdated((task) => {
      mark(
        ["tasks"],
        keys.task(task.id),
        keys.taskEvents(task.id),
        keys.taskDiff(task.id),
        keys.verification(task.id),
        keys.checkpoints(task.id),
        ["dashboard"],
      );
    }),
  ];
  return () => {
    if (timer) clearTimeout(timer);
    for (const s of subscriptions) void s.then((unlisten) => unlisten());
  };
}
