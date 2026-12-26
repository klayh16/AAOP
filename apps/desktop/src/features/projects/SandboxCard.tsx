import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { describeError, getSandbox, setSandbox, type SandboxSettings } from "../../lib/api";

const lines = (text: string) =>
  text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

/**
 * Claude Code's OS sandbox for the shell, per project (ADR-027). Inside it, writes stay in the
 * worktree and network goes only to listed hosts, so AAOP allows those commands on its own.
 */
export function SandboxCard({ projectId }: { projectId: string }) {
  const current = useQuery({
    queryKey: ["sandbox", projectId],
    queryFn: () => getSandbox(projectId),
  });
  const data = current.data && Array.isArray(current.data.domains) ? current.data : null;
  // Keyed by what is stored, so the lists start again from it after each save.
  return <SandboxEditor key={JSON.stringify(data)} projectId={projectId} data={data} />;
}

function SandboxEditor({ projectId, data }: { projectId: string; data: SandboxSettings | null }) {
  const client = useQueryClient();
  const uid = useId();
  const [domains, setDomains] = useState(data?.domains.join("\n") ?? "");
  const [paths, setPaths] = useState(data?.writePaths.join("\n") ?? "");
  const save = useMutation({
    mutationFn: (s: SandboxSettings) => setSandbox(projectId, s),
    meta: { success: "Sandbox settings saved" },
    onSettled: () => void client.invalidateQueries({ queryKey: ["sandbox"] }),
  });
  const enabled = data?.enabled ?? false;
  const dirty =
    data !== null &&
    (lines(domains).join("\n") !== data.domains.join("\n") ||
      lines(paths).join("\n") !== data.writePaths.join("\n"));
  const settings = (on: boolean): SandboxSettings => ({
    enabled: on,
    domains: lines(domains),
    writePaths: lines(paths),
  });
  return (
    <section className="ao-card" aria-label="Sandboxed shell">
      <div className="flex flex-col gap-1">
        <h2 className="heading m-0">Sandboxed shell</h2>
        <p className="ao-prose small m-0 text-ink-muted">
          Claude Code runs its shell commands in a macOS sandbox: they can write only inside the
          task&apos;s worktree and the folders below, and reach only the hosts below. AAOP then
          allows those commands on its own, even ones it cannot read, unless they are high risk or
          match an always-ask rule. A command that asks to run outside the sandbox waits for you as
          usual.
        </p>
      </div>
      <label className="ao-guidance-toggle small">
        <input
          type="checkbox"
          checked={enabled}
          disabled={!data || save.isPending}
          onChange={(e) => save.mutate(settings(e.target.checked))}
        />
        <span className="flex flex-col gap-0.5">
          <span>Run Claude Code&apos;s shell in the sandbox</span>
          <span className="text-ink-muted">Applies to sessions started after the change.</span>
        </span>
      </label>
      <div className="ao-sandbox-lists">
        <div className="flex flex-col gap-1">
          <label className="label text-ink-muted" htmlFor={`${uid}-domains`}>
            Hosts commands may reach
          </label>
          <textarea
            id={`${uid}-domains`}
            className="ao-field mono-small"
            rows={4}
            value={domains}
            placeholder={"registry.npmjs.org\n*.expo.dev"}
            onChange={(e) => setDomains(e.target.value)}
          />
          <span className="small text-ink-faint">
            One per line. Other hosts are blocked without asking you.
          </span>
        </div>
        <div className="flex flex-col gap-1">
          <label className="label text-ink-muted" htmlFor={`${uid}-paths`}>
            Folders outside the worktree commands may write
          </label>
          <textarea
            id={`${uid}-paths`}
            className="ao-field mono-small"
            rows={4}
            value={paths}
            placeholder={"~/.npm"}
            onChange={(e) => setPaths(e.target.value)}
          />
          <span className="small text-ink-faint">One per line, such as package caches.</span>
        </div>
      </div>
      <ul className="small m-0 flex list-disc flex-col gap-0.5 pl-5 text-ink-muted">
        <li>Jest hangs with watchman in the sandbox: run it with --no-watchman.</li>
        <li>Simulators, Docker and tools that write elsewhere ask to run outside the sandbox.</li>
        <li>Edit, Write and web tools are not sandboxed; they follow your approval rules.</li>
      </ul>
      {save.error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(save.error)}
        </p>
      ) : null}
      <div className="flex justify-end">
        <Button disabled={!dirty || save.isPending} onClick={() => save.mutate(settings(enabled))}>
          Save lists
        </Button>
      </div>
    </section>
  );
}
