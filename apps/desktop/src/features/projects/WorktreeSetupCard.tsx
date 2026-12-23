import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { QueryState } from "../../components/aaop/EmptyState";
import { Field } from "../../components/aaop/Layout";
import { describeError, setWorktreeSetup, type Project, type WorktreeSetup } from "../../lib/api";
import { keys, useWorktreeSetup } from "../../lib/queries";

/** The project's worktree setup preset (ADR-013): files to copy, then commands to run. */
export function WorktreeSetupCard({ project }: { project: Project }) {
  const setup = useWorktreeSetup(project.id);
  const [editing, setEditing] = useState(false);
  return (
    <section aria-label="Worktree setup" className="ao-card">
      <div className="flex items-center gap-2">
        <h2 className="heading m-0">Worktree setup</h2>
        <div className="flex-1" />
        {!editing && setup.data ? (
          <Button size="sm" onClick={() => setEditing(true)}>
            Edit steps
          </Button>
        ) : null}
      </div>
      <p className="small m-0 text-ink-muted">
        A new worktree has only tracked files. These steps run before the agent starts; if one fails
        the task is blocked and the agent is not launched.
      </p>
      <QueryState query={setup} what="the setup preset" />
      {setup.data ? (
        editing ? (
          <SetupEditor
            projectId={project.id}
            initial={setup.data}
            onDone={() => setEditing(false)}
          />
        ) : (
          <SetupView setup={setup.data} />
        )
      ) : null}
    </section>
  );
}

function SetupView({ setup }: { setup: WorktreeSetup }) {
  return (
    <>
      <div className="flex flex-col gap-1">
        <span className="label text-ink-faint">Copy from the project folder</span>
        {setup.copyFiles.length ? (
          <div className="mono flex flex-col gap-[2px]">
            {setup.copyFiles.map((f) => (
              <span key={f}>{f}</span>
            ))}
          </div>
        ) : (
          <span className="small text-ink-faint">Nothing</span>
        )}
        <span className="small text-ink-faint">
          Contents are never shown or logged. Paths must stay inside the project.
        </span>
      </div>
      <div className="flex flex-col gap-1">
        <span className="label text-ink-faint">Then run, in order</span>
        {setup.setupCommands.length ? (
          <div
            className="mono grid items-center gap-x-2 gap-y-1"
            style={{ gridTemplateColumns: "20px minmax(0,1fr) auto" }}
          >
            {setup.setupCommands.map((c, i) => (
              <div key={i} className="contents">
                <span className="text-ink-faint">{i + 1}</span>
                <span>{[c.executable, ...c.args].join(" ")}</span>
                <span className="small text-ink-faint">
                  {Math.round(setup.timeoutSeconds / 60)} min
                </span>
              </div>
            ))}
          </div>
        ) : (
          <span className="small text-ink-faint">Nothing</span>
        )}
      </div>
    </>
  );
}

interface CommandDraft {
  executable: string;
  args: string;
}

function SetupEditor({
  projectId,
  initial,
  onDone,
}: {
  projectId: string;
  initial: WorktreeSetup;
  onDone: () => void;
}) {
  const client = useQueryClient();
  const [files, setFiles] = useState(initial.copyFiles.join("\n"));
  const [commands, setCommands] = useState<CommandDraft[]>(
    initial.setupCommands.map((c) => ({ executable: c.executable, args: c.args.join(" ") })),
  );
  const [minutes, setMinutes] = useState(String(Math.round(initial.timeoutSeconds / 60)));
  const save = useMutation({
    meta: { success: "Worktree setup saved" },
    mutationFn: () =>
      setWorktreeSetup(projectId, {
        copyFiles: files
          .split("\n")
          .map((f) => f.trim())
          .filter(Boolean),
        setupCommands: commands
          .filter((c) => c.executable.trim())
          .map((c) => ({
            executable: c.executable.trim(),
            args: c.args.split(/\s+/).filter(Boolean),
          })),
        timeoutSeconds: Math.round(Number(minutes) * 60),
      }),
    onSuccess: (saved) => {
      client.setQueryData(keys.worktreeSetup(projectId), saved);
      onDone();
    },
  });
  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(e) => {
        e.preventDefault();
        save.mutate();
      }}
    >
      <Field
        label="Copy from the project folder"
        htmlFor="copy-files"
        hint="one path per line, e.g. .env"
      >
        <textarea
          id="copy-files"
          className="ao-field mono"
          style={{ minHeight: 56 }}
          value={files}
          onChange={(e) => setFiles(e.target.value)}
        />
      </Field>
      <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
        <legend className="label mb-1 p-0 text-ink-muted">
          Then run, in order{" "}
          <span className="text-ink-faint">
            · executable and arguments; no shell, quotes are not interpreted
          </span>
        </legend>
        {commands.map((c, i) => (
          <div
            key={i}
            className="grid gap-2"
            style={{ gridTemplateColumns: "140px minmax(0,1fr) auto" }}
          >
            <input
              className="ao-field mono"
              aria-label={`Command ${i + 1} executable`}
              placeholder="pnpm"
              value={c.executable}
              onChange={(e) =>
                setCommands(
                  commands.map((x, j) => (j === i ? { ...x, executable: e.target.value } : x)),
                )
              }
            />
            <input
              className="ao-field mono"
              aria-label={`Command ${i + 1} arguments`}
              placeholder="install --frozen-lockfile"
              value={c.args}
              onChange={(e) =>
                setCommands(commands.map((x, j) => (j === i ? { ...x, args: e.target.value } : x)))
              }
            />
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setCommands(commands.filter((_, j) => j !== i))}
            >
              Remove
            </Button>
          </div>
        ))}
        <div>
          <Button
            size="sm"
            variant="ghost"
            onClick={() => setCommands([...commands, { executable: "", args: "" }])}
          >
            Add command
          </Button>
        </div>
      </fieldset>
      <Field label="Time limit per command (minutes)" htmlFor="setup-timeout">
        <input
          id="setup-timeout"
          className="ao-field"
          style={{ maxWidth: 120 }}
          inputMode="numeric"
          value={minutes}
          onChange={(e) => setMinutes(e.target.value)}
        />
      </Field>
      {save.isError ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(save.error)}
        </p>
      ) : null}
      <div className="flex gap-2">
        <Button type="submit" variant="primary" size="sm" disabled={save.isPending}>
          Save steps
        </Button>
        <Button size="sm" variant="ghost" onClick={onDone}>
          Cancel
        </Button>
      </div>
    </form>
  );
}
