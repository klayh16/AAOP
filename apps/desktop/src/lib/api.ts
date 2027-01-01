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
  /** Pinned projects come first, latest pin on top (at most three). */
  pinnedAt: string | null;
  /** The latest change to one of its tasks or sessions. */
  lastActivityAt: string | null;
}

export const MAX_PINNED_PROJECTS = 3;

export function setProjectPinned(projectId: string, pinned: boolean): Promise<Project> {
  return invoke<Project>("project_set_pinned", { projectId, pinned });
}

export function addProject(path: string): Promise<Project> {
  return invoke<Project>("project_add", { path });
}

/** Creates `parentDir/name` as a new Git repository and adds it (ADR-022). */
export function createProject(parentDir: string, name: string): Promise<Project> {
  return invoke<Project>("project_create", { parentDir, name });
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
  /** Unanswered requests are denied after this long (30–3600). */
  approvalTimeoutSeconds: number;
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
  worktreeSetupLogPath: string | null;
  worktreeRemovedAt: string | null;
  permissionPolicy: PermissionPolicy;
  createdAt: string;
  updatedAt: string;
  startedAt: string | null;
  completedAt: string | null;
  /** Silence before a stall is suggested (TDS §6.1). */
  stallAfterSeconds: number;
  stallSuggestedAt: string | null;
  stallReason: "silence" | "repeat" | null;
  stallDismissedAt: string | null;
  provider: ProviderInstallation["provider"];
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
  /** The agent CLI to run on; Claude Code when omitted. */
  provider?: ProviderInstallation["provider"];
}

export interface TaskFilter {
  projectId?: string | null;
  statuses?: TaskStatus[];
}

export interface SessionBrief {
  id: string;
  status: SessionStatus;
  modelName: string | null;
  lastActivityAt: string | null;
}

/** A task with what list and detail views show next to it. */
export interface TaskListItem extends Task {
  projectName: string | null;
  primarySession: SessionBrief | null;
  sessionCount: number;
  /** When the worktree was removed: whether its branch went too. */
  branchDeleted: boolean;
}

export interface TaskEvent {
  id: string;
  taskId: string;
  eventType: string;
  occurredAt: string;
  payload: Record<string, unknown>;
}

export interface DiffFile {
  path: string;
  status: "added" | "modified" | "deleted" | "renamed" | "copied" | "type_changed" | "untracked";
  additions: number | null;
  deletions: number | null;
}

export interface Diff {
  baseRef: string;
  files: DiffFile[];
  patch: string;
  truncated: boolean;
}

/** The exact prompt a first launch of this contract sends. */
export function previewPrompt(contract: TaskContract): Promise<string> {
  return invoke<string>("task_preview_prompt", { contract });
}

export function createTask(input: NewTask): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_create", { input });
}

export function listTasks(filters: TaskFilter = {}): Promise<TaskListItem[]> {
  return invoke<TaskListItem[]>("task_list", { filters });
}

export function getTask(taskId: string): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_get", { taskId });
}

export function getTaskEvents(taskId: string): Promise<TaskEvent[]> {
  return invoke<TaskEvent[]>("task_get_events", { taskId });
}

export function getTaskDiff(taskId: string): Promise<Diff> {
  return invoke<Diff>("task_get_diff", { taskId });
}

export function getTaskSetupLog(taskId: string): Promise<string | null> {
  return invoke<string | null>("task_get_setup_log", { taskId });
}

/** `deleteBranch`: also delete the branch when nothing on it is missing elsewhere (ADR-030). */
export function removeTaskWorktree(
  taskId: string,
  force: boolean,
  deleteBranch = false,
): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_remove_worktree", { taskId, force, deleteBranch });
}

// --- Worktree setup preset (ADR-013) ---

export interface SetupCommand {
  executable: string;
  args: string[];
}

export interface WorktreeSetup {
  copyFiles: string[];
  setupCommands: SetupCommand[];
  timeoutSeconds: number;
}

/** A task worktree with its size and whether removing it loses nothing (ADR-013). */
export interface WorktreeInfo {
  taskId: string;
  sizeBytes: number | null;
  changes: number;
  safe: boolean;
  reason: string | null;
  /** Commits only on the task's branch (not in its base or the plan branch). */
  uniqueCommits: number | null;
  /** The branch can go with the worktree: nothing on it is missing elsewhere. */
  branchDeletable: boolean;
}
export interface RemoveReport {
  removed: string[];
  branchesDeleted: string[];
  skipped: { taskId: string; reason: string }[];
}
export function getWorktreeReport(projectId: string): Promise<WorktreeInfo[]> {
  return invoke<WorktreeInfo[]>("project_worktree_report", { projectId });
}
/** Removes several worktrees, never forcing; branches are kept. */
export function removeWorktrees(
  projectId: string,
  taskIds: string[],
  deleteBranches = false,
): Promise<RemoveReport> {
  return invoke<RemoveReport>("project_remove_worktrees", { projectId, taskIds, deleteBranches });
}

export function getWorktreeSetup(projectId: string): Promise<WorktreeSetup> {
  return invoke<WorktreeSetup>("project_get_worktree_setup", { projectId });
}

export function setWorktreeSetup(projectId: string, setup: WorktreeSetup): Promise<WorktreeSetup> {
  return invoke<WorktreeSetup>("project_set_worktree_setup", { projectId, setup });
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

export function detectProviders(
  path?: string,
  provider?: ProviderInstallation["provider"],
): Promise<ProviderInstallation[]> {
  return invoke<ProviderInstallation[]>("provider_detect_installations", {
    path: path ?? null,
    provider: provider ?? null,
  });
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
  title: string | null;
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
  /** This session continues that one's conversation (`--resume`, TDS §12.3). */
  resumedFromSessionId: string | null;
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
  /** Continue the previous primary session instead of starting fresh; `prompt` is the follow-up. */
  resume?: boolean;
}

export function launchSession(input: LaunchInput): Promise<AgentSession> {
  return invoke<AgentSession>("session_launch", { input });
}

export function interruptSession(sessionId: string): Promise<AgentSession> {
  return invoke<AgentSession>("session_interrupt", { sessionId });
}

export interface SessionListItem extends AgentSession {
  projectName: string | null;
  taskId: string | null;
  taskTitle: string | null;
}

export interface SessionFilter {
  projectId?: string | null;
  taskId?: string | null;
  statuses?: SessionStatus[];
}

export function listSessions(
  filters: SessionFilter = {},
  limit?: number,
): Promise<SessionListItem[]> {
  return invoke<SessionListItem[]>("session_list", { filters, limit: limit ?? null });
}

export function getSession(sessionId: string): Promise<SessionListItem> {
  return invoke<SessionListItem>("session_get", { sessionId });
}

export interface LogChunk {
  text: string;
  offset: number;
  nextOffset: number;
  size: number;
}

export function getSessionLogs(
  sessionId: string,
  stream: "stdout" | "stderr",
  offset = 0,
  limit = 256 * 1024,
): Promise<LogChunk> {
  return invoke<LogChunk>("session_get_logs", { sessionId, stream, offset, limit });
}

// --- Approvals (TDS §5.11, §7.5.1) ---

export type ApprovalStatus = "pending" | "approved" | "rejected" | "expired" | "cancelled";
export type DecisionSource = "user" | "timeout" | "app_unavailable" | "policy" | "auto";
export type ApprovalScope = "once" | "session";

export interface Approval {
  id: string;
  taskId: string | null;
  sessionId: string | null;
  toolName: string | null;
  scope: ApprovalScope;
  requestId: string | null;
  operationType: string;
  operationPayload: { tool_name?: string; input?: unknown };
  artifactFingerprint: string | null;
  evidenceRefs: string[];
  riskLevel: "low" | "medium" | "high" | "critical";
  status: ApprovalStatus;
  requestedAt: string;
  timeoutAt: string | null;
  decidedAt: string | null;
  decisionSource: DecisionSource | null;
  decisionNote: string | null;
}

export interface ApprovalRisk {
  level: "low" | "medium" | "high" | "critical";
  text: string;
}

/** What a tool call does and where the risk is, read by AAOP from the input (TDS §7.5.1). */
export interface ApprovalAnalysis {
  /** What the agent says the call is for, when it sent one. */
  description: string | null;
  actions: string[];
  /** Highest first; empty when it only reads. */
  risks: ApprovalRisk[];
  level: ApprovalRisk["level"];
}

export interface ApprovalListItem extends Approval {
  taskTitle: string | null;
  sessionTitle: string | null;
  workingDirectory: string | null;
  analysis?: ApprovalAnalysis;
  /** The user's rules this request matches (ADR-025). */
  matchedRules?: MatchedRule[];
}

// Approval rules and automatic approval (ADR-025).
export type RuleKind = "ask" | "allow";
export type AutoMode = "off" | "rules" | "low";

export interface ApprovalRule {
  id: string;
  /** `null`: every project. */
  projectId: string | null;
  kind: RuleKind;
  pattern: string;
  note: string | null;
  createdAt: string;
}

export interface MatchedRule {
  id: string;
  kind: RuleKind;
  pattern: string;
}

export interface RuleVerdict {
  analysis: ApprovalAnalysis;
  matched: MatchedRule[];
  autoAllow: string | null;
  whyNot: string | null;
  parts: PartVerdict[];
}

export type PartOutcome = "asked" | "allowed_by_rule" | "builtin_safe" | "risky" | "not_covered";

/** One part of a request (`npm run typecheck`, `Write src/a.ts`) and how AAOP read it. */
export interface PartVerdict {
  text: string;
  outcome: PartOutcome;
  rule: string | null;
  risk: string | null;
  /** The part's own highest risk. */
  riskLevel?: ApprovalRisk["level"] | null;
  /** A pattern covering this part; for a part AAOP cannot fully read, the exact command. */
  suggestion?: string | null;
  /** AAOP cannot tell everything this part runs; only an exact allow rule covers it. */
  opaque?: boolean;
  opaqueReason?: string | null;
}

export function listApprovalRules(projectId: string | null): Promise<ApprovalRule[]> {
  return invoke<ApprovalRule[]>("approval_rules_list", { projectId });
}
export function addApprovalRule(
  projectId: string | null,
  kind: RuleKind,
  pattern: string,
  note: string | null,
): Promise<ApprovalRule> {
  return invoke<ApprovalRule>("approval_rule_add", { projectId, kind, pattern, note });
}
export function deleteApprovalRule(id: string): Promise<unknown> {
  return invoke<unknown>("approval_rule_delete", { id });
}
export function getApprovalAuto(projectId: string): Promise<AutoMode> {
  return invoke<AutoMode>("project_approval_auto", { projectId });
}
export function setApprovalAuto(projectId: string, mode: AutoMode): Promise<AutoMode> {
  return invoke<AutoMode>("project_set_approval_auto", { projectId, mode });
}
/** A project's shell sandbox for Claude Code (ADR-027). */
export interface SandboxSettings {
  enabled: boolean;
  domains: string[];
  writePaths: string[];
}
export function getSandbox(projectId: string): Promise<SandboxSettings> {
  return invoke<SandboxSettings>("project_sandbox", { projectId });
}
export function setSandbox(projectId: string, settings: SandboxSettings): Promise<SandboxSettings> {
  return invoke<SandboxSettings>("project_set_sandbox", { projectId, settings });
}
/** What a project's recent requests say about its rules. */
export interface RuleInsights {
  days: number;
  suggestions: { pattern: string; count: number; lastAt: string }[];
  usage: { ruleId: string; count: number }[];
  neverApplies: { ruleId: string; reason: string; detail: string }[];
}
export function getRuleInsights(projectId: string): Promise<RuleInsights> {
  return invoke<RuleInsights>("approval_rule_insights", { projectId });
}
/** Whether agents in a project get AAOP's command guidance (on by default). */
export function getAgentGuidance(projectId: string): Promise<boolean> {
  return invoke<boolean>("project_agent_guidance", { projectId });
}
export function setAgentGuidance(projectId: string, on: boolean): Promise<boolean> {
  return invoke<boolean>("project_set_agent_guidance", { projectId, on });
}
/** What AAOP would do with a command, without running it. */
export function testApprovalRule(projectId: string | null, command: string): Promise<RuleVerdict> {
  return invoke<RuleVerdict>("approval_rule_test", { projectId, command });
}

/** A rule being considered from an approval; nothing is stored. */
export interface RuleCandidate {
  kind: RuleKind;
  pattern: string;
  allProjects: boolean;
}

export interface RulePreview {
  projectId: string | null;
  projectName: string | null;
  mode: AutoMode;
  verdict: RuleVerdict;
  /** Stored always-ask rules the request matches; allow rules never win over them. */
  blockingAsk: ApprovalRule[];
}

/** What a request would get with some more rules, before any is added. */
export function previewRulesForApproval(
  approvalId: string,
  candidates: RuleCandidate[],
): Promise<RulePreview> {
  return invoke<RulePreview>("approval_rule_preview", { approvalId, candidates });
}

export interface ApprovalPage {
  items: ApprovalListItem[];
  total: number;
}

/** One page of approvals; `total` counts every match. */
export function getApprovalPage(
  filters: ApprovalFilter,
  offset: number,
  limit: number,
): Promise<ApprovalPage> {
  return invoke<ApprovalPage>("approval_page", { filters, offset, limit });
}

export interface ApprovalFilter {
  statuses?: ApprovalStatus[];
  sessionId?: string | null;
  taskId?: string | null;
  since?: string | null;
  decisionSources?: DecisionSource[];
}

export function listApprovals(
  filters: ApprovalFilter = {},
  limit = 200,
): Promise<ApprovalListItem[]> {
  return invoke<ApprovalListItem[]>("approval_list", { filters, limit });
}

export function decideApproval(
  approvalId: string,
  choice: "allow" | "deny",
  scope: ApprovalScope = "once",
  message: string | null = null,
): Promise<ApprovalListItem> {
  return invoke<ApprovalListItem>("approval_decide", { approvalId, choice, scope, message });
}

/** True when this Claude Code installation can route permission prompts to AAOP. */
export function bridgeAvailable(installation: ProviderInstallation | undefined): boolean {
  return installation?.capabilities.capabilities?.approval_events === "supported";
}

// --- Checkpoints, stalls and recovery (TDS §5.12, §6.1, §12) ---

export type CheckpointSource = "app" | "agent" | "user";

export interface CheckpointEntry {
  text: string;
  source: CheckpointSource;
}

export interface Checkpoint {
  id: string;
  taskId: string;
  version: number;
  phase: string;
  confirmed: CheckpointEntry[];
  rejectedHypotheses: CheckpointEntry[];
  nextSteps: CheckpointEntry[];
  unverified: CheckpointEntry[];
  artifactRefs: string[];
  contractVersion: number;
  createdAt: string;
}

export type CheckpointEdit = Pick<
  Checkpoint,
  "confirmed" | "rejectedHypotheses" | "nextSteps" | "unverified"
>;

export function listCheckpoints(taskId: string): Promise<Checkpoint[]> {
  return invoke<Checkpoint[]>("checkpoint_list", { taskId });
}

export function saveCheckpoint(
  taskId: string,
  expectedVersion: number,
  edit: CheckpointEdit,
): Promise<Checkpoint> {
  return invoke<Checkpoint>("checkpoint_save", { taskId, expectedVersion, edit });
}

export function dismissStall(taskId: string): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_dismiss_stall", { taskId });
}

export function markStalled(taskId: string): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_mark_stalled", { taskId });
}

/** The next turn of the task's conversation (ADR-021). */
export function followUp(taskId: string, message: string): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_follow_up", { taskId, message });
}

/** End the conversation; checks run if the project has presets. */
export function finishTask(taskId: string): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_finish", { taskId });
}

export function setStallAfter(taskId: string, seconds: number): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_set_stall_after", { taskId, seconds });
}

export function markFailedAfterCheck(taskId: string, note: string): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_mark_failed_after_check", { taskId, note });
}

// --- Claude Code external observation (TDS §7.5) ---

export type IntegrationAction = "install" | "uninstall";
export type IntegrationState =
  "not_installed" | "installed" | "needs_repair" | "unsupported" | "settings_invalid";

export interface IntegrationStatus {
  state: IntegrationState;
  settingsPath: string;
  problem: string | null;
  gitIgnored: boolean | null;
}

export interface IntegrationPreview {
  action: IntegrationAction;
  settingsPath: string;
  before: string | null;
  after: string | null;
  beforeHash: string;
  excludePath: string | null;
  excludeLine: string | null;
  changes: boolean;
}

export interface ObservationDiagnostics {
  received: number;
  rateLimited: number;
  outsideProjects: number;
  rejected: number;
  invalid: number;
}

export function getObservationStatus(projectId: string): Promise<IntegrationStatus> {
  return invoke<IntegrationStatus>("observation_status", { projectId });
}

export function previewObservation(
  projectId: string,
  action: IntegrationAction,
): Promise<IntegrationPreview> {
  return invoke<IntegrationPreview>("observation_preview", { projectId, action });
}

export function applyObservation(
  projectId: string,
  action: IntegrationAction,
  beforeHash: string,
): Promise<IntegrationStatus> {
  return invoke<IntegrationStatus>("observation_apply", { projectId, action, beforeHash });
}

export function getObservationDiagnostics(): Promise<ObservationDiagnostics> {
  return invoke<ObservationDiagnostics>("observation_diagnostics");
}

// --- Verification (TDS §11) ---

export type VerificationStatus =
  | "queued"
  | "running"
  | "passed"
  | "failed"
  | "environment_failure"
  | "timed_out"
  | "cancelled"
  | "mutated_artifact";

export interface VerificationCommand {
  id: string;
  projectId: string;
  name: string;
  executable: string;
  args: string[];
  relativeCwd: string;
  timeoutSeconds: number;
  required: boolean;
  /** Plan steps run only `every_step` presets; milestone gates and other tasks run all. */
  runAt: RunAt;
  createdAt: string;
  updatedAt: string;
}

export type RunAt = "every_step" | "milestone_gate";

export interface VerificationCommandInput {
  id?: string | null;
  name: string;
  executable: string;
  args: string[];
  relativeCwd: string;
  timeoutSeconds: number;
  required: boolean;
  runAt?: RunAt;
}

export interface VerificationRun {
  id: string;
  taskId: string;
  projectId: string | null;
  commandId: string | null;
  commandName: string;
  argv: string[];
  workingDirectory: string;
  artifactFingerprint: string | null;
  artifactFingerprintAfter: string | null;
  status: VerificationStatus;
  exitCode: number | null;
  stdoutLogPath: string | null;
  stderrLogPath: string | null;
  startedAt: string | null;
  endedAt: string | null;
  summary: string | null;
}

export interface RunView extends VerificationRun {
  /** The files changed since this run: history, not current evidence. */
  stale: boolean;
}

export interface VerificationView {
  presets: VerificationCommand[];
  latest: RunView[];
  history: VerificationRun[];
  currentFingerprint: string | null;
  fingerprintProblem: string | null;
  running: boolean;
}

export function listVerificationCommands(projectId: string): Promise<VerificationCommand[]> {
  return invoke<VerificationCommand[]>("project_list_verification_commands", { projectId });
}

export function saveVerificationCommand(
  projectId: string,
  input: VerificationCommandInput,
): Promise<VerificationCommand> {
  return invoke<VerificationCommand>("project_save_verification_command", { projectId, input });
}

export function deleteVerificationCommand(commandId: string): Promise<void> {
  return invoke("project_delete_verification_command", { commandId }).then(() => undefined);
}

export function runVerification(taskId: string): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_run_verification", { taskId });
}

export function cancelVerification(taskId: string): Promise<void> {
  return invoke("task_cancel_verification", { taskId }).then(() => undefined);
}

export function getVerification(taskId: string): Promise<VerificationView> {
  return invoke<VerificationView>("task_get_verification", { taskId });
}

export function acceptManually(taskId: string, note: string): Promise<TaskListItem> {
  return invoke<TaskListItem>("task_accept_manual", { taskId, note });
}

export function getVerificationLog(runId: string, stream: "stdout" | "stderr"): Promise<string> {
  return invoke<string>("verification_get_log", { runId, stream });
}

export const TOPIC_VERIFICATION_UPDATED = "aaop://verification-updated";

export function onVerificationUpdated(handler: (taskId: string) => void): Promise<UnlistenFn> {
  return listen<{ schemaVersion: 1; taskId: string }>(TOPIC_VERIFICATION_UPDATED, (e) => {
    handler(e.payload.taskId);
  });
}

// --- Dashboard and activity (TDS §13.2, §13.6) ---

export interface DashboardSummary {
  sessionsByStatus: Partial<Record<SessionStatus, number>>;
  tasksByStatus: Partial<Record<TaskStatus, number>>;
  activeSessions: SessionListItem[];
  attentionSessions: SessionListItem[];
  activeTasks: TaskListItem[];
  recentEvents: AgentEvent[];
  providers: ProviderInstallation[];
  projectCount: number;
  pendingApprovals: ApprovalListItem[];
}

export function getDashboard(): Promise<DashboardSummary> {
  return invoke<DashboardSummary>("dashboard_get_summary");
}

export interface EventFilter {
  projectId?: string | null;
  taskId?: string | null;
  sessionId?: string | null;
  provider?: string | null;
  eventTypes?: string[];
  sources?: AgentEvent["source"][];
}

export interface EventCursor {
  receivedAt: string;
  id: string;
}

export function listEvents(
  filters: EventFilter = {},
  before: EventCursor | null = null,
  limit = 200,
): Promise<AgentEvent[]> {
  return invoke<AgentEvent[]>("events_list", { filters, before, limit });
}

/** The session screen's timeline filter. `all_with_hooks` is All for an observed session. */
export type TimelineQuery = "all" | "all_with_hooks" | "tools" | "messages" | "app" | "hooks";

export interface EventPage {
  events: AgentEvent[];
  /** Events that match the filter, on every page. */
  total: number;
}

/** One page of a session's timeline, newest first. */
export function getSessionEventsPage(
  sessionId: string,
  filter: TimelineQuery,
  offset: number,
  limit: number,
): Promise<EventPage> {
  return invoke<EventPage>("session_events_page", { sessionId, filter, offset, limit });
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
export const TOPIC_TASK_UPDATED = "aaop://task-updated";
export const TOPIC_APPROVAL_UPDATED = "aaop://approval-updated";

export function onApprovalUpdated(handler: (approval: Approval) => void): Promise<UnlistenFn> {
  return listen<{ schemaVersion: 1; approval: Approval }>(TOPIC_APPROVAL_UPDATED, (e) => {
    handler(e.payload.approval);
  });
}

export function onTaskUpdated(handler: (task: Task) => void): Promise<UnlistenFn> {
  return listen<{ schemaVersion: 1; task: Task }>(TOPIC_TASK_UPDATED, (e) => {
    handler(e.payload.task);
  });
}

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

// ---- Plans (ADR-022) ----

export type PlanStatus =
  "drafting" | "draft" | "active" | "paused" | "milestone_review" | "done" | "cancelled";
export type StepStatus =
  | "pending"
  | "running"
  | "with_you"
  | "reviewing"
  | "awaiting_merge"
  | "merged"
  | "conflict"
  | "needs_you"
  | "skipped"
  | "cancelled";

export interface Plan {
  id: string;
  projectId: string;
  title: string;
  sourcePath: string;
  /** What the user described directly (also docs/plan/BRIEF.md). */
  brief: string;
  /** The plan's documents on the plan branch (docs/plan/...). */
  documents: string[];
  provider: ProviderInstallation["provider"];
  status: PlanStatus;
  statusReason: string | null;
  maxParallel: number;
  maxAutoRetries: number;
  /** A reviewer agent looks at each step whose checks passed (M9.2). */
  reviewEnabled: boolean;
  /** Without checks, a step the reviewer approved counts as accepted (ADR-024). */
  autoAcceptUnchecked: boolean;
  /** Ready steps merge and milestones are approved without the user (ADR-024). */
  autoMerge: boolean;
  /** The last milestone of a round always waits for the user (ADR-028). */
  finalReview: boolean;
  /** How many times the plan was reopened after it was done (0: never). */
  round: number;
  /** The interview before planning (ADR-029); null until it starts or is skipped. */
  clarify: Clarify | null;
  /** The hidden task that checks the plan branch at milestone gates. */
  integrationTaskId: string | null;
  plannerSessionId: string | null;
  baseCommit: string | null;
  branchName: string | null;
  worktreePath: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface PlanMilestone {
  id: string;
  planId: string;
  position: number;
  name: string;
  /** The reopening this milestone was added in (0: the original plan). */
  round: number;
  /** What the user should try when reviewing the milestone. */
  checklist: string[];
  /** Items of the review list the user ticked, by text. */
  checklistDone: string[];
  approvedAt: string | null;
  /** Checks of the plan branch at this milestone's gate. */
  checkStatus: "running" | "passed" | "failed" | "skipped" | null;
  checkNote: string | null;
}

export interface PlanStep {
  id: string;
  planId: string;
  milestoneId: string;
  position: number;
  key: string;
  title: string;
  objective: string;
  sections: string[];
  constraints: string[];
  acceptanceCriteria: Criterion[];
  dependsOn: string[];
  taskId: string | null;
  status: StepStatus;
  statusReason: string | null;
  autoRetriesUsed: number;
  orchestratedSessionId: string | null;
  snapshotCommit: string | null;
  mergeCommit: string | null;
  review: StepReview | null;
  reviewSessionId: string | null;
  updatedAt: string;
}

/** The reviewer's verdict on a step (advice; the checks are the evidence). */
export interface StepReview {
  verdict: "approve" | "changes_requested" | "none";
  summary: string;
  findings: {
    file: string;
    line: number | null;
    severity: "blocker" | "major" | "minor";
    summary: string;
  }[];
  /** One answer per acceptance criterion the reviewer judged. */
  criteria?: { id: string; met: boolean; note: string }[];
  sessionId?: string | null;
}

export interface PlanDetail extends Plan {
  milestones: PlanMilestone[];
  steps: PlanStep[];
  /** Problems that keep a draft from being approved. */
  problems: string[];
  currentMilestoneId: string | null;
  /** The discussion with the planning agent while the plan is a draft. */
  messages: PlanMessage[];
}

export interface PlanMessage {
  id: string;
  planId: string;
  role: "user" | "agent";
  text: string;
  /** For an agent reply: what it changed in the outline. */
  note: string | null;
  sessionId: string | null;
  createdAt: string;
}

/** A message to the planning agent about the draft (ADR-022). */
export function discussPlan(planId: string, message: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_discuss", { planId, message });
}

export interface StepOutline {
  key: string;
  title: string;
  objective: string;
  sections: string[];
  constraints: string[];
  acceptanceCriteria: Criterion[];
  dependsOn: string[];
}

export interface PlanOutline {
  /** `checklist`: what the user should try when reviewing the milestone. */
  milestones: { name: string; checklist?: string[]; steps: StepOutline[] }[];
}

/** How a criterion is checked: a test or check command, the reviewer, or the user trying it. */
export type CriterionCheck = "test" | "review" | "you";
export interface Criterion {
  text: string;
  check: CriterionCheck;
}

export interface NewPlan {
  projectId: string;
  title: string;
  /** Files to import, anywhere on disk; copied to docs/plan/ on the plan branch. */
  documents?: string[];
  /** What to build, described directly. Documents, a brief or both. */
  brief?: string;
  provider?: ProviderInstallation["provider"];
  maxParallel?: number;
  maxAutoRetries?: number;
  reviewEnabled?: boolean;
  autoAcceptUnchecked?: boolean;
  autoMerge?: boolean;
  finalReview?: boolean;
}

export function listPlans(): Promise<PlanDetail[]> {
  return invoke<PlanDetail[]>("plan_list");
}
export function getPlan(planId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_get", { planId });
}
export function createPlan(input: NewPlan): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_create", { input });
}
export function startPlanDrafting(planId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_start_drafting", { planId });
}
export function savePlanSteps(planId: string, outline: PlanOutline): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_save_steps", { planId, outline });
}
export function approvePlan(planId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_approve", { planId });
}
export function mergePlanStep(stepId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_merge_step", { stepId });
}
export function resolvePlanConflict(stepId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_resolve_conflict", { stepId });
}
/** The step's agent fixes what the reviewer found (no automatic retry is spent). */
export function fixPlanStep(stepId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_fix_step", { stepId });
}
/** Runs the plan branch's checks again at the milestone gate. */
export function recheckPlanMilestone(planId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_recheck_milestone", { planId });
}
export function skipPlanStep(stepId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_skip_step", { stepId });
}
export function approvePlanMilestone(planId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_approve_milestone", { planId });
}
export function setPlanPaused(planId: string, paused: boolean): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_set_paused", { planId, paused });
}
export interface PlanSettings {
  maxParallel: number;
  maxAutoRetries: number;
  reviewEnabled: boolean;
  autoAcceptUnchecked: boolean;
  autoMerge: boolean;
  finalReview: boolean;
}

/** Steps at a time, automatic retries and the reviewer, after the plan is created. */
export function updatePlanSettings(planId: string, settings: PlanSettings): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_update_settings", { planId, settings });
}

export interface QuestionOption {
  label: string;
  description: string;
}
export interface Question {
  id: string;
  topic: string;
  question: string;
  why: string;
  options: QuestionOption[];
  recommended: number | null;
  multi: boolean;
}
export interface Answer {
  choice: number[];
  other: string;
  /** Whether `other` is part of the answer (false: kept but not sent). */
  useOther: boolean;
  /** Left to the agent. */
  delegate: boolean;
}
export interface Clarify {
  state: "working" | "asking" | "done" | "skipped" | "failed";
  sessionId: string | null;
  rounds: { questions: Question[]; answers: Record<string, Answer> }[];
  coverage: { area: string; state: "clear" | "assumed" | "missing" }[];
  requirements: string | null;
  note: string | null;
  /** When the interview follows a reopening: what the user wrote. */
  feedback?: string | null;
}

/** The interviewer reads the plan's sources and asks what is unclear (ADR-029). */
export function startPlanClarify(planId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_start_clarify", { planId });
}
/** Sends the answers; `finish` asks for the requirements instead of more questions. */
export function answerPlanQuestions(
  planId: string,
  answers: Record<string, Answer>,
  finish = false,
): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_answer_questions", { planId, answers, finish });
}
export function skipPlanClarify(planId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_skip_clarify", { planId });
}
/** Saves what the user ticked in a milestone's "Try it yourself" list. */
export function setChecklistDone(milestoneId: string, items: string[]): Promise<void> {
  return invoke("plan_set_checklist_done", { milestoneId, items }).then(() => undefined);
}
export function savePlanRequirements(planId: string, text: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_save_requirements", { planId, text });
}

/** Reopens a done plan: the planning agent proposes the next milestones (ADR-028). */
export function reopenPlan(
  planId: string,
  feedback: string,
  clarifyFirst = false,
): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_reopen", { planId, feedback, clarifyFirst });
}
/** At a milestone waiting for review: a fix step joins the milestone (ADR-031). */
export function requestPlanChanges(planId: string, feedback: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_request_changes", { planId, feedback });
}
/** Drops the milestones proposed after reopening; the plan is done again. */
export function discardPlanReopen(planId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_discard_reopen", { planId });
}

export function cancelPlan(planId: string): Promise<PlanDetail> {
  return invoke<PlanDetail>("plan_cancel", { planId });
}

export const TOPIC_PLAN_UPDATED = "aaop://plan-updated";

export function onPlanUpdated(handler: (planId: string) => void): Promise<UnlistenFn> {
  return listen<{ schemaVersion: 1; planId: string }>(TOPIC_PLAN_UPDATED, (e) => {
    handler(e.payload.planId);
  });
}

/** The plan's steps as an editable outline (what `plan_save_steps` takes). */
export function outlineOf(plan: PlanDetail): PlanOutline {
  return {
    milestones: plan.milestones.map((m) => ({
      name: m.name,
      checklist: m.checklist,
      steps: plan.steps
        .filter((s) => s.milestoneId === m.id)
        .map((s) => ({
          key: s.key,
          title: s.title,
          objective: s.objective,
          sections: s.sections,
          constraints: s.constraints,
          acceptanceCriteria: s.acceptanceCriteria,
          dependsOn: s.dependsOn,
        })),
    })),
  };
}
