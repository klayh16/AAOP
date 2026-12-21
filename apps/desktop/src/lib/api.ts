import { invoke } from "@tauri-apps/api/core";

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

export function describeError(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}
