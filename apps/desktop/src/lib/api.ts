import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Stable error envelope from the Rust side (TDS §14.7). Commands reject with this. */
export interface ApiError {
  code: string;
  message: string;
  retryable: boolean;
}

export interface RuntimeStatus {
  schemaVersion: 1;
  appVersion: string;
  milestone: string;
  databaseSchemaVersion: number;
}

export function getRuntimeStatus(): Promise<RuntimeStatus> {
  return invoke<RuntimeStatus>("app_get_runtime_status");
}

// --- Projects (TDS §5.2, §14.2) ---

export interface Project {
  id: string;
  name: string;
  rootPath: string;
  displayPath: string;
  isGit: boolean;
  gitRemoteUrl: string | null;
  defaultBranch: string | null;
  createdAt: string;
  updatedAt: string;
  archivedAt: string | null;
}

export function addProject(path: string): Promise<Project> {
  return invoke<Project>("project_add", { path });
}

export function listProjects(includeArchived = false): Promise<Project[]> {
  return invoke<Project[]>("project_list", { includeArchived });
}

export function getProject(projectId: string): Promise<Project> {
  return invoke<Project>("project_get", { projectId });
}

// --- Tasks (TDS §5.3, §6.1, §14.3) ---

export type TaskStatus =
  | "draft"
  | "ready"
  | "queued"
  | "running"
  | "waiting_for_input"
  | "waiting_for_approval"
  | "blocked"
  | "verifying"
  | "succeeded"
  | "failed"
  | "stalled"
  | "budget_exhausted"
  | "completed_unverified"
  | "accepted_manual"
  | "cancelled";

export type TaskPhase = "plan" | "investigate" | "implement" | "verify" | "deliver" | "unknown";
export type TaskPriority = "low" | "normal" | "high";
export type PermissionBridge = "aaop_mcp" | "static" | "none";

export interface AcceptanceCriterion {
  id: string;
  description: string;
  verification: "command" | "manual" | "manual_or_command";
}

export interface PermissionPolicy {
  mode: string | null;
  allowedTools: string[];
  disallowedTools: string[];
  bridge: PermissionBridge;
}

export interface TaskContract {
  title: string;
  description: string;
  objective: string;
  constraints: string[];
  acceptanceCriteria: AcceptanceCriterion[];
  deliveryRequirements: string[];
}

export interface Task extends TaskContract {
  id: string;
  projectId: string | null;
  requirementsVersion: number;
  status: TaskStatus;
  statusReason: string | null;
  phase: TaskPhase;
  priority: TaskPriority;
  budgetMaxAttempts: number | null;
  budgetMaxDurationSeconds: number | null;
  budgetMaxCostUsd: number | null;
  attemptsUsed: number;
  baseRef: string | null;
  branchName: string | null;
  worktreePath: string | null;
  permissionPolicy: PermissionPolicy;
  createdAt: string;
  updatedAt: string;
  startedAt: string | null;
  completedAt: string | null;
}

/** Omitted optional fields take the Rust defaults. */
export interface NewTask extends Pick<TaskContract, "title" | "objective"> {
  projectId: string | null;
  description?: string;
  constraints?: string[];
  acceptanceCriteria?: AcceptanceCriterion[];
  deliveryRequirements?: string[];
  priority?: TaskPriority;
  budgetMaxAttempts?: number | null;
  budgetMaxDurationSeconds?: number | null;
  budgetMaxCostUsd?: number | null;
  permissionPolicy?: Partial<PermissionPolicy>;
}

export interface TaskFilter {
  projectId?: string | null;
  statuses?: TaskStatus[];
}

export function createTask(input: NewTask): Promise<Task> {
  return invoke<Task>("task_create", { input });
}

export function listTasks(filters: TaskFilter = {}): Promise<Task[]> {
  return invoke<Task[]>("task_list", { filters });
}

export function getTask(taskId: string): Promise<Task> {
  return invoke<Task>("task_get", { taskId });
}

// --- Providers (TDS §5.4, §7.2, §14.1) ---

export type Support = "supported" | "partial" | "unsupported" | "unknown";
export type Availability = "available" | "missing" | "invalid" | "needs_auth" | "unknown";

export interface Capabilities {
  launch: Support;
  stream_events: Support;
  resume_session: Support;
  list_sessions: Support;
  send_message_to_running_session: Support;
  interrupt_managed_process: Support;
  stop_external_session: Support;
  observe_external_sessions: Support;
  approval_events: Support;
  tool_events: Support;
  usage_metrics: Support;
}

export interface ProbeResult {
  version: string | null;
  availability: Availability;
  flags: Record<string, boolean>;
  capabilities: Capabilities;
  problem: string | null;
}

export interface ProviderInstallation {
  id: string;
  provider: "claude_code" | "codex" | "gemini_cli" | "system";
  executablePath: string;
  version: string | null;
  availability: Availability;
  capabilities: ProbeResult;
  lastProbedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export function detectProviders(path?: string): Promise<ProviderInstallation[]> {
  return invoke<ProviderInstallation[]>("provider_detect_installations", { path: path ?? null });
}

export function listProviders(): Promise<ProviderInstallation[]> {
  return invoke<ProviderInstallation[]>("provider_list_installations");
}

// --- Sessions (TDS §5.5, §5.7, §14.4, §14.8) ---

export type SessionStatus =
  | "discovering"
  | "starting"
  | "running"
  | "waiting_for_input"
  | "waiting_for_approval"
  | "idle"
  | "interrupting"
  | "interrupted"
  | "completed"
  | "failed"
  | "unknown";

export interface AgentSession {
  id: string;
  providerInstallationId: string | null;
  provider: ProviderInstallation["provider"];
  providerSessionId: string | null;
  projectId: string | null;
  origin: "managed" | "observed" | "imported";
  controlMode: "owned_process" | "provider_api" | "observe_only";
  status: SessionStatus;
  statusReason: string | null;
  executablePathSnapshot: string | null;
  workingDirectory: string | null;
  processId: number | null;
  processGroupId: number | null;
  processStartedAt: string | null;
  stdoutOffset: number;
  stderrOffset: number;
  permissionBridge: PermissionBridge;
  startedAt: string | null;
  lastActivityAt: string | null;
  endedAt: string | null;
  exitCode: number | null;
  modelName: string | null;
  usage: Record<string, unknown> | null;
  capabilitiesSnapshot: Partial<Capabilities>;
  stdoutLogPath: string | null;
  stderrLogPath: string | null;
  transcriptPath: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface AgentEvent {
  schemaVersion: 1;
  id: string;
  sessionId: string | null;
  taskId: string | null;
  provider: AgentSession["provider"];
  providerEventId: string | null;
  eventType: string;
  source: "stdout" | "stderr" | "hook" | "app" | "provider_api" | "recovery" | "verification";
  occurredAt: string | null;
  receivedAt: string;
  sequenceNo: number | null;
  summary: string;
  payload: Record<string, unknown>;
  rawPayloadRef: string | null;
}

export interface LaunchInput {
  projectId: string;
  taskId?: string | null;
  prompt?: string;
  installationId?: string | null;
}

export function launchSession(input: LaunchInput): Promise<AgentSession> {
  return invoke<AgentSession>("session_launch", { input });
}

export function interruptSession(sessionId: string): Promise<AgentSession> {
  return invoke<AgentSession>("session_interrupt", { sessionId });
}

export function listSessions(projectId?: string | null, limit?: number): Promise<AgentSession[]> {
  return invoke<AgentSession[]>("session_list", {
    projectId: projectId ?? null,
    limit: limit ?? null,
  });
}

export function getSession(sessionId: string): Promise<AgentSession> {
  return invoke<AgentSession>("session_get", { sessionId });
}

export function getSessionEvents(
  sessionId: string,
  afterSequenceNo = 0,
  limit = 500,
): Promise<AgentEvent[]> {
  return invoke<AgentEvent[]>("session_get_events", { sessionId, afterSequenceNo, limit });
}

/** States the runtime can stop (a `starting` session has no recorded process yet). */
const STOPPABLE: readonly SessionStatus[] = ["running", "waiting_for_approval"];

/** Stop is shown only for an owned process whose capability snapshot supports it (TDS §7.9). */
export function canStop(session: AgentSession): boolean {
  return (
    session.controlMode === "owned_process" &&
    session.capabilitiesSnapshot.interrupt_managed_process === "supported" &&
    STOPPABLE.includes(session.status)
  );
}

// --- Live updates (TDS §8.6) ---

export const TOPIC_SESSION_UPDATED = "aaop://session-updated";
export const TOPIC_AGENT_EVENT = "aaop://agent-event";

export function onSessionUpdated(handler: (session: AgentSession) => void): Promise<UnlistenFn> {
  return listen<{ schemaVersion: 1; session: AgentSession }>(TOPIC_SESSION_UPDATED, (e) => {
    handler(e.payload.session);
  });
}

export function onAgentEvent(handler: (event: AgentEvent) => void): Promise<UnlistenFn> {
  return listen<AgentEvent>(TOPIC_AGENT_EVENT, (e) => {
    handler(e.payload);
  });
}

export function describeError(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}
