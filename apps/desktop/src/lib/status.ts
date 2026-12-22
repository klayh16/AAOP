// Every task, session and check state with its tone, glyph and user-facing label (TDS §13.7).
// Ported from the design system (components/bundle.js). `unknown` and the unverified states
// never use the success tone.

export type Tone =
  "running" | "approval" | "attention" | "failed" | "success" | "unverified" | "neutral";
export type Glyph =
  | "empty"
  | "dashed"
  | "spin"
  | "half"
  | "alert"
  | "pause"
  | "slash"
  | "cross"
  | "check"
  | "ring-check"
  | "question";

export interface StatusInfo {
  tone: Tone;
  glyph: Glyph;
  label: string;
}

const s = (tone: Tone, glyph: Glyph, label: string): StatusInfo => ({ tone, glyph, label });

export const STATUS: Record<string, StatusInfo> = {
  draft: s("neutral", "empty", "Draft"),
  ready: s("neutral", "empty", "Ready"),
  queued: s("neutral", "dashed", "Queued"),
  discovering: s("neutral", "dashed", "Discovering"),
  starting: s("running", "spin", "Starting"),
  // A past event, not a live state: never spins.
  started: s("running", "empty", "Started"),
  approval_requested: s("approval", "empty", "Approval requested"),
  running: s("running", "half", "Running"),
  verifying: s("running", "half", "Verifying"),
  idle: s("neutral", "empty", "Idle"),
  waiting_for_approval: s("approval", "alert", "Waiting for approval"),
  // For a task: the agent finished its turn and waits for a follow-up or Finish (ADR-021).
  waiting_for_input: s("approval", "alert", "Your turn"),
  blocked: s("attention", "pause", "Blocked"),
  stalled: s("attention", "pause", "Stalled"),
  budget_exhausted: s("attention", "pause", "Budget exhausted"),
  interrupting: s("neutral", "spin", "Interrupting"),
  interrupted: s("neutral", "slash", "Interrupted"),
  cancelled: s("neutral", "slash", "Cancelled"),
  failed: s("failed", "cross", "Failed"),
  environment_failure: s("failed", "cross", "Environment failure"),
  mutated_artifact: s("failed", "cross", "Mutated artifact"),
  timed_out: s("failed", "cross", "Timed out"),
  succeeded: s("success", "check", "Succeeded"),
  passed: s("success", "check", "Passed"),
  available: s("success", "check", "Available"),
  completed: s("neutral", "ring-check", "Completed"),
  completed_unverified: s("unverified", "ring-check", "Completed · unverified"),
  accepted_manual: s("unverified", "ring-check", "Accepted manually"),
  // Plans and their steps (ADR-022).
  drafting: s("running", "spin", "Drafting"),
  active: s("running", "half", "Active"),
  paused: s("neutral", "pause", "Paused"),
  milestone_review: s("approval", "alert", "Milestone review"),
  done: s("success", "check", "Done"),
  pending: s("neutral", "empty", "Pending"),
  with_you: s("approval", "alert", "With you"),
  reviewing: s("running", "half", "Reviewing"),
  awaiting_merge: s("approval", "alert", "Ready to merge"),
  merged: s("success", "check", "Merged"),
  conflict: s("failed", "cross", "Conflict"),
  needs_you: s("attention", "pause", "Needs you"),
  skipped: s("neutral", "slash", "Skipped"),
  unknown: s("neutral", "question", "Unknown"),
};

export function statusInfo(status: string): StatusInfo {
  return STATUS[status] ?? s("neutral", "question", "Unknown");
}

/** Sessions that may still have a live process. */
export const ACTIVE_SESSION_STATUSES = [
  "starting",
  "running",
  "waiting_for_input",
  "waiting_for_approval",
  "interrupting",
] as const;

export const ATTENTION_TASK_STATUSES = [
  "waiting_for_input",
  "failed",
  "blocked",
  "stalled",
  "budget_exhausted",
  "completed_unverified",
] as const;

export const DONE_TASK_STATUSES = ["succeeded", "accepted_manual", "cancelled"] as const;

/** Task states from which the user may launch (first run or an explicit retry, TDS §6.1). */
export const LAUNCHABLE_TASK_STATUSES = [
  "ready",
  "blocked",
  "failed",
  "stalled",
  "budget_exhausted",
  "completed_unverified",
] as const;

export function includes<T extends string>(list: readonly T[], value: string): value is T {
  return (list as readonly string[]).includes(value);
}
