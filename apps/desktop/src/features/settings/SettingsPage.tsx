import { useMutation, useQueryClient } from "@tanstack/react-query";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp, type ThemeChoice } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { Card, Field, KeyValues, PageHeader, Title } from "../../components/aaop/Layout";
import { StatusBadge } from "../../components/aaop/Status";
import { describeError, detectProviders } from "../../lib/api";
import { ago, homePath } from "../../lib/format";
import { useObservationDiagnostics, useProviders } from "../../lib/queries";

export function SettingsPage() {
  const providers = useProviders();
  const client = useQueryClient();
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);
  const detect = useMutation({
    mutationFn: (path?: string) => detectProviders(path),
    onSuccess: () => void client.invalidateQueries(),
  });
  const choose = async () => {
    const file = await open({
      directory: false,
      multiple: false,
      title: "Choose the claude executable",
    });
    if (typeof file === "string") detect.mutate(file);
  };

  return (
    <>
      <PageHeader>
        <Title>Settings</Title>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-auto">
        <div className="flex max-w-[760px] flex-col gap-6 p-6">
          <Card label="Provider">
            <div className="flex items-center gap-2">
              <h2 className="heading m-0">Claude Code</h2>
              <div className="flex-1" />
              <Button
                size="sm"
                disabled={detect.isPending}
                onClick={() => detect.mutate(undefined)}
              >
                {detect.isPending ? "Detecting…" : "Detect again"}
              </Button>
              <Button
                size="sm"
                variant="ghost"
                disabled={detect.isPending}
                onClick={() => void choose()}
              >
                Choose executable…
              </Button>
            </div>
            <p className="small m-0 text-ink-muted">
              AAOP runs your installed Claude Code with your own sign-in. It probes{" "}
              <span className="mono-small">--version</span> and{" "}
              <span className="mono-small">--help</span> and only uses flags the installed version
              lists.
            </p>
            {detect.isError ? (
              <p role="alert" className="small m-0 text-failed">
                {describeError(detect.error)}
              </p>
            ) : null}
            <QueryState query={providers} what="providers" />
            {providers.data && providers.data.length === 0 ? (
              <EmptyState
                kind="error"
                title="Claude Code not found"
                body="Install it (https://code.claude.com), or choose the executable if it is somewhere AAOP does not look."
              />
            ) : null}
            {providers.data?.map((p) => (
              <div key={p.id} className="flex flex-col gap-2 border-t border-line pt-3">
                <div className="flex items-center gap-2">
                  <StatusBadge
                    status={p.availability === "available" ? "available" : "failed"}
                    label={
                      p.availability === "available"
                        ? "Available"
                        : p.availability.replace("_", " ")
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
                          v === "partial"
                            ? `${k.replace(/_/g, " ")} (partial)`
                            : k.replace(/_/g, " "),
                        )
                        .join(", ") || "nothing",
                    ],
                  ]}
                />
              </div>
            ))}
          </Card>
          <ObservationDiagnosticsCard />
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
