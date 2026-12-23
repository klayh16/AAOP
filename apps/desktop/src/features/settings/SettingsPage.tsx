import { useMutation, useQueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp, type ThemeChoice } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { Card, Field, KeyValues, PageHeader, Title } from "../../components/aaop/Layout";
import { StatusBadge } from "../../components/aaop/Status";
import { describeError, detectProviders } from "../../lib/api";
import { ago, homePath } from "../../lib/format";
import { EXPERIMENTAL_NOTE, PROVIDERS } from "../../lib/providers";
import { useObservationDiagnostics, useProviders } from "../../lib/queries";
import { ApprovalRulesCard } from "../approvals/ApprovalRulesCard";

export function SettingsPage() {
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);
  return (
    <>
      <PageHeader>
        <Title>Settings</Title>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-auto">
        <div className="flex max-w-[760px] flex-col gap-6 p-6">
          {(["claude_code", "codex", "gemini_cli"] as const).map((id) => (
            <ProviderCard key={id} id={id} />
          ))}
          <ObservationDiagnosticsCard />
          <ApprovalRulesCard projectId={null} />
          <Card label="Appearance">
            <h2 className="heading m-0">Appearance</h2>
            <Field label="Theme" htmlFor="theme">
              <select
                id="theme"
                className="ao-field"
                style={{ maxWidth: 240 }}
                value={theme}
                onChange={(e) => setTheme(e.target.value as ThemeChoice)}
              >
                <option value="system">Match the system</option>
                <option value="dark">Dark</option>
                <option value="light">Light</option>
              </select>
            </Field>
          </Card>
        </div>
      </div>
    </>
  );
}

/** Hook events AAOP received or dropped since it started (TDS §7.5). */
function ObservationDiagnosticsCard() {
  const d = useObservationDiagnostics();
  return (
    <Card label="Observation">
      <h2 className="heading m-0">Observed sessions</h2>
      <p className="small m-0 text-ink-muted">
        Hook events from Claude Code sessions started outside AAOP, since AAOP started. Turn
        observation on per project in Projects.
      </p>
      <QueryState query={d} what="observation counters" />
      {d.data ? (
        <KeyValues
          items={[
            ["Received", String(d.data.received)],
            ["Dropped: rate limit", String(d.data.rateLimited)],
            ["Dropped: folder not in a project", String(d.data.outsideProjects)],
            ["Dropped: too large or malformed", String(d.data.rejected + d.data.invalid)],
          ]}
        />
      ) : null}
    </Card>
  );
}

const INSTALL_HINT: Record<string, string> = {
  claude_code:
    "Install it (https://code.claude.com), or choose the executable if it is somewhere AAOP does not look.",
  codex: "Install it with `npm install -g @openai/codex`, or choose the executable.",
  gemini_cli: "Install it with `npm install -g @google/gemini-cli`, or choose the executable.",
};

/** One agent CLI: where it is, what this version supports, and whether it is verified. */
function ProviderCard({ id }: { id: "claude_code" | "codex" | "gemini_cli" }) {
  const providers = useProviders();
  const client = useQueryClient();
  const meta = PROVIDERS[id];
  const detect = useMutation({
    meta: { success: "Detection finished" },
    mutationFn: (path?: string) => detectProviders(path, id),
    onSuccess: () => void client.invalidateQueries(),
  });
  const choose = async () => {
    const file = await open({
      directory: false,
      multiple: false,
      title: `Choose the ${meta.name} executable`,
    });
    if (typeof file === "string") detect.mutate(file);
  };
  const mine = providers.data?.filter((p) => p.provider === id) ?? [];
  return (
    <Card label={meta.name}>
      <div className="flex items-center gap-2">
        <h2 className="heading m-0">{meta.name}</h2>
        {meta.experimental ? <span className="ao-chip">Experimental</span> : null}
        <div className="flex-1" />
        <Button size="sm" disabled={detect.isPending} onClick={() => detect.mutate(undefined)}>
          {detect.isPending ? "Detecting…" : "Detect again"}
        </Button>
        <Button size="sm" variant="ghost" disabled={detect.isPending} onClick={() => void choose()}>
          Choose executable…
        </Button>
      </div>
      <p className="small m-0 text-ink-muted">
        AAOP runs your installed {meta.name} with your own sign-in. It probes the CLI&apos;s version
        and help and only uses flags the installed version lists.
      </p>
      {meta.experimental ? <p className="small m-0 text-ink-muted">{EXPERIMENTAL_NOTE}</p> : null}
      {detect.isError ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(detect.error)}
        </p>
      ) : null}
      <QueryState query={providers} what="providers" />
      {providers.data && mine.length === 0 ? (
        <EmptyState kind="empty" title={`${meta.name} not found`} body={INSTALL_HINT[id] ?? ""} />
      ) : null}
      {mine.map((p) => (
        <div key={p.id} className="flex flex-col gap-2 border-t border-line pt-3">
          <div className="flex items-center gap-2">
            <StatusBadge
              status={p.availability === "available" ? "available" : "failed"}
              label={
                p.availability === "available" ? "Available" : p.availability.replace("_", " ")
              }
              plain
            />
            <span className="mono-small">{homePath(p.executablePath)}</span>
          </div>
          <KeyValues
            items={[
              ["Version", p.version ?? "unknown"],
              ["Checked", ago(p.lastProbedAt) + " ago"],
              ...(p.capabilities.problem
                ? [["Problem", p.capabilities.problem] as [string, string]]
                : []),
              [
                "Supported here",
                Object.entries(p.capabilities.capabilities ?? {})
                  .filter(([, v]) => v === "supported" || v === "partial")
                  .map(([k, v]) =>
                    v === "partial" ? `${k.replace(/_/g, " ")} (partial)` : k.replace(/_/g, " "),
                  )
                  .join(", ") || "nothing",
              ],
            ]}
          />
        </div>
      ))}
    </Card>
  );
}
