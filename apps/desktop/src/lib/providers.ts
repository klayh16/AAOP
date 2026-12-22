import type { ProviderInstallation } from "./api";

export type ProviderId = ProviderInstallation["provider"];

/** Display facts per provider. `experimental`: not yet checked against a real, signed-in run. */
export const PROVIDERS: Record<ProviderId, { name: string; experimental: boolean }> = {
  claude_code: { name: "Claude Code", experimental: false },
  codex: { name: "Codex", experimental: true },
  gemini_cli: { name: "Gemini CLI", experimental: true },
  system: { name: "AAOP", experimental: false },
};

export function providerName(p: ProviderId | string | null | undefined): string {
  return (p && PROVIDERS[p as ProviderId]?.name) || "Unknown provider";
}

export const EXPERIMENTAL_NOTE =
  "Experimental: AAOP's support for this CLI follows its published docs and has not yet been checked with a real, signed-in run.";

/** Permission modes each provider can honour (the backend refuses any other). */
export const MODES_BY_PROVIDER: Record<
  string,
  { value: string; label: string; bridge?: boolean }[]
> = {
  claude_code: [
    {
      value: "manual",
      label: "Ask me: anything not allowed waits for my decision in AAOP",
      bridge: true,
    },
    { value: "dontAsk", label: "Don't ask: deny anything not allowed" },
    {
      value: "acceptEdits",
      label: "Accept edits: file edits allowed, other tools denied unless allowed",
    },
    { value: "plan", label: "Plan only: no changes" },
  ],
  codex: [
    {
      value: "dontAsk",
      label: "Workspace sandbox: may change files in the task's worktree; Codex does not ask",
    },
    { value: "plan", label: "Read-only sandbox: no changes" },
  ],
  gemini_cli: [
    { value: "dontAsk", label: "Default: tools that need approval are not run" },
    { value: "acceptEdits", label: "Accept edits: file edits run without asking" },
    { value: "plan", label: "Plan only: no changes" },
  ],
};
