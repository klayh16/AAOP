import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { useApp } from "../../app/store";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import { Field, PageHeader, Spacer, Title } from "../../components/aaop/Layout";
import { StatusBadge } from "../../components/aaop/Status";
import {
  bridgeAvailable,
  createTask,
  describeError,
  launchSession,
  previewPrompt,
  type AcceptanceCriterion,
  type TaskContract,
} from "../../lib/api";
import { EXPERIMENTAL_NOTE, MODES_BY_PROVIDER, PROVIDERS, providerName } from "../../lib/providers";
import { usePresets, useProjects, useProviders, useWorktreeSetup } from "../../lib/queries";

const TIMEOUTS: { seconds: number; label: string }[] = [
  { seconds: 60, label: "1 minute" },
  { seconds: 300, label: "5 minutes" },
  { seconds: 600, label: "10 minutes" },
  { seconds: 1800, label: "30 minutes" },
  { seconds: 3600, label: "1 hour" },
];

export function NewTaskPage({ projectId: initialProject }: { projectId: string | undefined }) {
  const navigate = useApp((s) => s.navigate);
  const client = useQueryClient();
  const projects = useProjects();
  const providers = useProviders();
  const [title, setTitle] = useState("");
  const [projectId, setProjectId] = useState(initialProject ?? "");
  const [objective, setObjective] = useState("");
  const [constraints, setConstraints] = useState<string[]>([""]);
  const [criteria, setCriteria] = useState<AcceptanceCriterion[]>([]);
  const [modeChoice, setMode] = useState<string | null>(null);
  const [providerChoice, setProviderChoice] = useState<string | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [approvalTimeout, setApprovalTimeout] = useState(600);
  const [allowed, setAllowed] = useState<string[]>([]);
  const [denied, setDenied] = useState<string[]>([]);
  const [attempts, setAttempts] = useState("3");
  const [error, setError] = useState<string | null>(null);

  const effectiveProject = projectId || projects.data?.[0]?.id || "";
  const project = projects.data?.find((p) => p.id === effectiveProject);
  // One available installation per provider, in display order.
  const available = (["claude_code", "codex", "gemini_cli"] as const)
    .map((id) => providers.data?.find((p) => p.provider === id && p.availability === "available"))
    .filter((p): p is NonNullable<typeof p> => p !== undefined);
  const provider = available.find((p) => p.provider === providerChoice) ?? available[0];
  const providerId = provider?.provider ?? "claude_code";
  const isClaude = providerId === "claude_code";
  const bridge = isClaude && bridgeAvailable(provider);
  const modes = (MODES_BY_PROVIDER[providerId] ?? []).filter((m) => !m.bridge || bridge);
  const mode =
    modeChoice && modes.some((m) => m.value === modeChoice)
      ? modeChoice
      : (modes[0]?.value ?? "dontAsk");
  const maxAttempts = attempts.trim() === "" ? null : Number(attempts);
  const attemptsValid = maxAttempts === null || (Number.isInteger(maxAttempts) && maxAttempts >= 1);
  const criteriaComplete = criteria.every((c) => c.description.trim() !== "");
  const launchable =
    title.trim() !== "" && objective.trim() !== "" && criteriaComplete && attemptsValid;

  const save = useMutation({
    meta: {
      success: (_data, andLaunch) => (andLaunch ? "Task created and launched" : "Task created"),
    },
    mutationFn: async (andLaunch: boolean) => {
      const task = await createTask({
        projectId: effectiveProject || null,
        title: title.trim() || "Untitled task",
        objective: objective.trim(),
        constraints: constraints.map((c) => c.trim()).filter(Boolean),
        acceptanceCriteria: criteria.filter((c) => c.description.trim()),
        permissionPolicy: {
          mode,
          allowedTools: isClaude ? allowed : [],
          disallowedTools: isClaude ? denied : [],
          approvalTimeoutSeconds: approvalTimeout,
        },
        budgetMaxAttempts: maxAttempts,
        provider: providerId,
      });
      if (andLaunch && effectiveProject) {
        try {
          await launchSession({ projectId: effectiveProject, taskId: task.id });
        } catch (e) {
          // The task exists; show why it did not start on its page.
          navigate({ name: "tasks", taskId: task.id, tab: "all" });
          throw e;
        }
      }
      return task;
    },
    onMutate: () => setError(null),
    onSuccess: (task) => {
      void client.invalidateQueries();
      navigate({ name: "tasks", taskId: task.id, tab: "all" });
    },
    onError: (e) => {
      void client.invalidateQueries();
      setError(describeError(e));
    },
  });

  if (projects.data && projects.data.length === 0) {
    return (
      <>
        <PageHeader>
          <Title>New task</Title>
        </PageHeader>
        <div className="p-6">
          <EmptyState
            title="Add a project first"
            body="A task runs in a project folder. Add one, then come back."
            action={<Button onClick={() => navigate({ name: "projects" })}>Open projects</Button>}
          />
        </div>
      </>
    );
  }

  return (
    <>
      <PageHeader>
        <button type="button" className="ao-link" onClick={() => navigate({ name: "tasks" })}>
          Tasks
        </button>
        <span className="small text-ink-faint">/</span>
        <Title>New task</Title>
        <StatusBadge status={launchable ? "ready" : "draft"} />
        <Spacer />
        <Button
          variant="ghost"
          disabled={objective.trim() === ""}
          onClick={() => setPreviewing(true)}
        >
          Preview prompt
        </Button>
        <Button variant="ghost" disabled={save.isPending} onClick={() => save.mutate(false)}>
          {launchable ? "Save" : "Save draft"}
        </Button>
        <Button
          variant="primary"
          kbd="⌘↵"
          disabled={!launchable || !provider || save.isPending}
          onClick={() => save.mutate(true)}
        >
          {save.isPending ? "Starting…" : "Launch"}
        </Button>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-auto">
        <div
          className="grid max-w-[1160px] items-start gap-8 p-6"
          style={{ gridTemplateColumns: "minmax(0,1fr) 320px" }}
          onKeyDown={(e) => {
            if (e.metaKey && e.key === "Enter" && launchable && provider) {
              e.preventDefault();
              save.mutate(true);
            }
          }}
        >
          <form className="flex min-w-0 flex-col gap-6" onSubmit={(e) => e.preventDefault()}>
            {error ? (
              <p role="alert" className="small m-0 text-failed">
                {error}
              </p>
            ) : null}
            <div
              className="grid gap-4"
              style={{ gridTemplateColumns: "minmax(0,2fr) minmax(0,1fr)" }}
            >
              <Field label="Title" htmlFor="t-title">
                <input
                  id="t-title"
                  className="ao-field"
                  value={title}
                  placeholder="Add a Contact section to the home page"
                  onChange={(e) => setTitle(e.target.value)}
                  autoFocus
                />
                <Help>
                  Short name for the task list and the branch; also the first line of the prompt.
                </Help>
              </Field>
              <Field label="Project" htmlFor="t-proj">
                <select
                  id="t-proj"
                  className="ao-field"
                  value={effectiveProject}
                  onChange={(e) => setProjectId(e.target.value)}
                >
                  {projects.data?.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                    </option>
                  ))}
                </select>
              </Field>
            </div>
            <Field label="Objective" htmlFor="t-obj" hint="required to launch">
              <textarea
                id="t-obj"
                className="ao-field"
                style={{ minHeight: 64, resize: "vertical" }}
                value={objective}
                placeholder="Add a Contact section at the bottom of the home page with an email address and a GitHub link, styled like the other sections. It must work on mobile."
                onChange={(e) => setObjective(e.target.value)}
              />
              <Help>
                What you want done, written like a request to a developer. This is the heart of the
                prompt; the agent plans the steps itself, so you do not need to.
              </Help>
            </Field>
            <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
              <legend className="label mb-1 p-0 text-ink-muted">Constraints</legend>
              <Help>Rules the agent must not break, one per line.</Help>
              {constraints.map((c, i) => (
                <input
                  key={i}
                  className="ao-field"
                  aria-label={`Constraint ${i + 1}`}
                  value={c}
                  placeholder={
                    i === 0 ? "Do not modify unrelated files." : "Do not add dependencies."
                  }
                  onChange={(e) =>
                    setConstraints(constraints.map((x, j) => (j === i ? e.target.value : x)))
                  }
                />
              ))}
              <div>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => setConstraints([...constraints, ""])}
                >
                  Add constraint
                </Button>
              </div>
            </fieldset>
            <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
              <legend className="label mb-1 p-0 text-ink-muted">Acceptance criteria</legend>
              <Help>
                How to tell the task is done; the agent reads these too. For checks AAOP runs
                itself, add verification presets to the project.
              </Help>
              {criteria.length > 0 ? (
                <div
                  className="grid items-center gap-2"
                  style={{ gridTemplateColumns: "44px minmax(0,1fr) 168px" }}
                >
                  {criteria.map((c, i) => (
                    <div key={c.id} className="contents">
                      <span className="mono-small text-ink-faint">{c.id}</span>
                      <input
                        className="ao-field"
                        aria-label={`${c.id} description`}
                        aria-invalid={c.description.trim() === ""}
                        value={c.description}
                        onChange={(e) =>
                          setCriteria(
                            criteria.map((x, j) =>
                              j === i ? { ...x, description: e.target.value } : x,
                            ),
                          )
                        }
                      />
                      <select
                        className="ao-field"
                        aria-label={`${c.id} evidence`}
                        value={c.verification}
                        onChange={(e) =>
                          setCriteria(
                            criteria.map((x, j) =>
                              j === i
                                ? {
                                    ...x,
                                    verification: e.target
                                      .value as AcceptanceCriterion["verification"],
                                  }
                                : x,
                            ),
                          )
                        }
                      >
                        <option value="manual">Manual review</option>
                        <option value="command">Command check</option>
                        <option value="manual_or_command">Manual or command</option>
                      </select>
                    </div>
                  ))}
                </div>
              ) : null}
              <div>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() =>
                    setCriteria([
                      ...criteria,
                      { id: `AC-${criteria.length + 1}`, description: "", verification: "manual" },
                    ])
                  }
                >
                  Add criterion
                </Button>
              </div>
            </fieldset>
            <fieldset className="m-0 flex flex-col gap-3 rounded-lg border border-line bg-bg-100 p-4">
              <legend className="heading px-1">Agent and permissions</legend>
              <Field label="Agent" htmlFor="t-provider">
                <select
                  id="t-provider"
                  className="ao-field"
                  value={providerId}
                  onChange={(e) => {
                    setProviderChoice(e.target.value);
                    setMode(null);
                  }}
                >
                  {available.map((p) => (
                    <option key={p.id} value={p.provider}>
                      {providerName(p.provider)} {p.version ?? ""}
                      {PROVIDERS[p.provider].experimental ? " (experimental)" : ""}
                    </option>
                  ))}
                </select>
              </Field>
              {provider && PROVIDERS[provider.provider].experimental ? (
                <p className="small m-0 text-ink-muted">{EXPERIMENTAL_NOTE}</p>
              ) : null}
              <Field label="Mode" htmlFor="t-mode">
                <select
                  id="t-mode"
                  className="ao-field"
                  value={mode}
                  onChange={(e) => setMode(e.target.value)}
                >
                  {modes.map((m) => (
                    <option key={m.value} value={m.value}>
                      {m.label}
                    </option>
                  ))}
                </select>
              </Field>
              {bridge ? (
                <Field label="Auto-deny after" htmlFor="t-timeout" hint="if nobody answers">
                  <select
                    id="t-timeout"
                    className="ao-field"
                    style={{ maxWidth: 240 }}
                    value={approvalTimeout}
                    onChange={(e) => setApprovalTimeout(Number(e.target.value))}
                  >
                    {TIMEOUTS.map((t) => (
                      <option key={t.seconds} value={t.seconds}>
                        {t.label}
                      </option>
                    ))}
                  </select>
                </Field>
              ) : null}
              {isClaude ? (
                <>
                  <ToolList
                    label="Always allowed"
                    values={allowed}
                    onChange={setAllowed}
                    placeholder="Read, Edit, Bash(pnpm test:*)"
                  />
                  <ToolList
                    label="Always denied"
                    values={denied}
                    onChange={setDenied}
                    placeholder="Bash(git push:*)"
                  />
                </>
              ) : null}
              <p className="small m-0 text-ink-faint">
                {!isClaude
                  ? `${providerName(providerId)} cannot ask AAOP for permission, so approvals do not apply; the mode above is the boundary.`
                  : bridge
                    ? "Tools on the allow list run without asking. Anything else waits for you in Approvals; if AAOP is closed or nobody answers in time, it is denied."
                    : "This Claude Code version cannot ask AAOP for permission, so tools that need it and are not allowed here are denied."}
              </p>
            </fieldset>
            <div className="grid gap-4" style={{ gridTemplateColumns: "repeat(3, minmax(0,1fr))" }}>
              <Field label="Max attempts" htmlFor="b-att">
                <input
                  id="b-att"
                  className="ao-field"
                  inputMode="numeric"
                  aria-invalid={!attemptsValid}
                  value={attempts}
                  onChange={(e) => setAttempts(e.target.value)}
                />
              </Field>
            </div>
          </form>
          <aside className="sticky top-6 flex flex-col gap-4">
            <section className="ao-card" style={{ gap: "var(--space-2)" }}>
              <h2 className="heading m-0">
                {launchable ? "Ready to launch" : "Before you can launch"}
              </h2>
              <ul className="small m-0 flex list-none flex-col gap-2 p-0">
                <Check ok={title.trim() !== ""}>Title written</Check>
                <Check ok={objective.trim() !== ""}>Objective written</Check>
                <Check ok={criteriaComplete}>Every criterion has a description</Check>
                <Check ok={Boolean(provider)}>
                  {provider
                    ? `${providerName(provider.provider)} ${provider.version ?? ""} available`
                    : "No agent CLI found (see Settings)"}
                </Check>
                {criteria.length === 0 || criteria.some((c) => c.verification !== "command") ? (
                  <li className="flex gap-2">
                    <StatusBadge status="completed_unverified" iconOnly plain />
                    Without automatic checks the task ends as unverified until you accept it.
                  </li>
                ) : null}
              </ul>
            </section>
            {project ? (
              <OnLaunch
                projectId={project.id}
                isGit={project.isGit}
                agent={providerName(providerId)}
              />
            ) : null}
          </aside>
        </div>
      </div>
      {previewing ? (
        <PromptPreview
          contract={{
            title: title.trim() || "Untitled task",
            description: "",
            objective: objective.trim(),
            constraints: constraints.map((c) => c.trim()).filter(Boolean),
            acceptanceCriteria: criteria.filter((c) => c.description.trim()),
            deliveryRequirements: [],
          }}
          onClose={() => setPreviewing(false)}
        />
      ) : null}
    </>
  );
}

function Check({ ok, children }: { ok: boolean; children: ReactNode }) {
  return (
    <li className="flex gap-2">
      <StatusBadge status={ok ? "passed" : "draft"} iconOnly plain />
      {children}
    </li>
  );
}

function OnLaunch({
  projectId,
  isGit,
  agent,
}: {
  projectId: string;
  isGit: boolean;
  agent: string;
}) {
  const setup = useWorktreeSetup(projectId);
  const presets = usePresets(projectId);
  return (
    <section className="ao-card" style={{ gap: "var(--space-2)" }}>
      <h2 className="heading m-0">On launch</h2>
      <ol className="small m-0 flex flex-col gap-1 pl-[18px] text-ink-muted">
        {isGit ? (
          <>
            <li>Create a worktree and branch from the current HEAD</li>
            {setup.data?.copyFiles.length ? (
              <li>
                Copy <span className="mono-small">{setup.data.copyFiles.join(", ")}</span>
              </li>
            ) : null}
            {setup.data?.setupCommands.map((c, i) => (
              <li key={i}>
                Run <span className="mono-small">{[c.executable, ...c.args].join(" ")}</span>
              </li>
            ))}
            <li>Start {agent} in that worktree</li>
          </>
        ) : (
          <>
            <li>Start {agent} in the project folder (not a Git repository: no worktree)</li>
            <li>Only one session can run in this project at a time</li>
          </>
        )}
        {presets.data && presets.data.length > 0 ? (
          <li>
            When it finishes, run{" "}
            <span className="mono-small">{presets.data.map((p) => p.name).join(", ")}</span> on its
            files
          </li>
        ) : (
          <li>When it finishes, the task is completed but unverified (no verification presets)</li>
        )}
      </ol>
    </section>
  );
}

/** Tool names as chips; Enter or comma adds one. */
function ToolList({
  label,
  values,
  onChange,
  placeholder,
}: {
  label: string;
  values: string[];
  onChange: (values: string[]) => void;
  placeholder: string;
}) {
  const [draft, setDraft] = useState("");
  const add = () => {
    const parts = draft
      .split(",")
      .map((p) => p.trim())
      .filter((p) => p && !values.includes(p));
    if (parts.length) onChange([...values, ...parts]);
    setDraft("");
  };
  const id = `tools-${label.replace(/\s+/g, "-").toLowerCase()}`;
  return (
    <Field label={label} htmlFor={id}>
      {values.length > 0 ? (
        <div className="flex flex-wrap gap-1">
          {values.map((v) => (
            <button
              key={v}
              type="button"
              className="ao-chip cursor-pointer"
              title="Remove"
              onClick={() => onChange(values.filter((x) => x !== v))}
            >
              {v} ×
            </button>
          ))}
        </div>
      ) : null}
      <input
        id={id}
        className="ao-field"
        placeholder={placeholder}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={add}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === ",") {
            e.preventDefault();
            add();
          }
        }}
      />
    </Field>
  );
}

function Help({ children }: { children: ReactNode }) {
  return <p className="small m-0 text-ink-faint">{children}</p>;
}

/** The exact prompt the first launch sends, composed by the backend (TDS §10.3). */
function PromptPreview({ contract, onClose }: { contract: TaskContract; onClose: () => void }) {
  const prompt = useQuery({
    queryKey: ["prompt-preview", contract],
    queryFn: () => previewPrompt(contract),
  });
  return (
    <Dialog.Root open onOpenChange={(o) => (o ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog" style={{ width: "min(720px, 92vw)" }}>
          <Dialog.Title className="heading m-0">Prompt the agent receives</Dialog.Title>
          <Dialog.Description className="small m-0 text-ink-muted">
            Built from the fields above when the task first launches. On a relaunch, AAOP also adds
            the task&apos;s checkpoint (what is known so far), never the previous conversation.
          </Dialog.Description>
          {prompt.data ? (
            <pre
              className="ao-code m-0 overflow-auto whitespace-pre-wrap"
              style={{ maxHeight: 420, wordBreak: "normal", overflowWrap: "anywhere" }}
              aria-label="Prompt"
            >
              {prompt.data}
            </pre>
          ) : (
            <QueryState query={prompt} what="the prompt" />
          )}
          <div className="flex justify-end">
            <Dialog.Close asChild>
              <Button>Close</Button>
            </Dialog.Close>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
