import { invoke } from "@tauri-apps/api/core";

/** Stable error envelope from the Rust side (TDS §14.7). */
export interface ApiError {
  code: string;
  message: string;
  retryable: boolean;
}

export interface RuntimeStatus {
  schemaVersion: 1;
  appVersion: string;
  milestone: string;
}

export function getRuntimeStatus(): Promise<RuntimeStatus> {
  return invoke<RuntimeStatus>("app_get_runtime_status");
}

export function describeError(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}
