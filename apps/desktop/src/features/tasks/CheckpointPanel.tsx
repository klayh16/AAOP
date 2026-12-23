import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import { EmptyState, QueryState } from "../../components/aaop/EmptyState";
import {
  describeError,
  saveCheckpoint,
  type Checkpoint,
  type CheckpointEdit,
  type CheckpointEntry,
  type TaskListItem,
} from "../../lib/api";
import { ago } from "../../lib/format";
import { keys, useCheckpoints } from "../../lib/queries";

const GROUPS = [
  { key: "confirmed", title: "Known", hint: "facts AAOP observed, or you or the agent stated" },
  { key: "rejectedHypotheses", title: "Ruled out", hint: "ideas that did not hold" },
  { key: "nextSteps", title: "Next steps", hint: "" },
  { key: "unverified", title: "Open questions", hint: "" },
] as const;

type GroupKey = (typeof GROUPS)[number]["key"];

function SourceChip({ entry }: { entry: CheckpointEntry }) {
  if (entry.source === "agent") {
    return (
      <span className="ao-chip" title="Reported by the agent; AAOP has not checked it">
        agent · unverified
      </span>
    );
  }
  return <span className="ao-chip">{entry.source === "app" ? "AAOP" : "you"}</span>;
}

function toEdit(c: Checkpoint | undefined): CheckpointEdit {
  return {
    confirmed: c?.confirmed ?? [],
    rejectedHypotheses: c?.rejectedHypotheses ?? [],
    nextSteps: c?.nextSteps ?? [],
    unverified: c?.unverified ?? [],
  };
}

/** What is known so far; a fresh session reads this instead of the transcript (TDS §5.12). */
export function CheckpointPanel({ task }: { task: TaskListItem }) {
  const client = useQueryClient();
  const versions = useCheckpoints(task.id);
  const [shown, setShown] = useState<number | null>(null);
  const [draft, setDraft] = useState<CheckpointEdit | null>(null);
  const latest = versions.data?.[0];
  const save = useMutation({
    meta: { success: "Checkpoint saved" },
    mutationFn: (edit: CheckpointEdit) => saveCheckpoint(task.id, latest?.version ?? 0, edit),
    onSuccess: () => {
      setDraft(null);
      setShown(null);
    },
    onSettled: () => void client.invalidateQueries({ queryKey: keys.checkpoints(task.id) }),
  });
  if (!versions.data) return <QueryState query={versions} what="the checkpoint" />;
  if (!latest && !draft) {
    return (
      <EmptyState
        title="No checkpoint yet"
        body="AAOP writes one when the task's session ends: what it observed, what the agent reported, and room for your notes. A fresh relaunch starts from it."
        action={<Button onClick={() => setDraft(toEdit(undefined))}>Write notes</Button>}
      />
    );
  }
  const current = versions.data.find((v) => v.version === shown) ?? latest;
  const viewingOld = current && latest && current.version !== latest.version;
  const data = draft ?? toEdit(current);

  const update = (key: GroupKey, list: CheckpointEntry[]) =>
    draft && setDraft({ ...draft, [key]: list });

  return (
    <div className="flex max-w-[860px] flex-col gap-4">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="heading m-0">Checkpoint</h3>
        {current ? (
          <span className="small text-ink-faint">
            version {current.version} · {ago(current.createdAt)} ago
          </span>
        ) : null}
        <div className="flex-1" />
        {versions.data.length > 1 && !draft ? (
          <select
            aria-label="Version"
            className="ao-field"
            style={{ width: 150 }}
            value={current?.version}
            onChange={(e) => setShown(Number(e.target.value))}
          >
            {versions.data.map((v) => (
              <option key={v.id} value={v.version}>
                Version {v.version}
                {v.version === latest?.version ? " (latest)" : ""}
              </option>
            ))}
          </select>
        ) : null}
        {draft ? (
          <>
            <Button size="sm" variant="ghost" onClick={() => setDraft(null)}>
              Cancel
            </Button>
            <Button
              size="sm"
              variant="primary"
              disabled={save.isPending}
              onClick={() => save.mutate(draft)}
            >
              Save as version {(latest?.version ?? 0) + 1}
            </Button>
          </>
        ) : !viewingOld ? (
          <Button size="sm" onClick={() => setDraft(toEdit(latest))}>
            Edit
          </Button>
        ) : null}
      </div>
      <p className="small m-0 text-ink-muted">
        A fresh relaunch gives the agent this summary instead of the previous conversation. Entries
        from the agent stay marked unverified until you confirm them.
      </p>
      {save.isError ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(save.error)}
        </p>
      ) : null}
      {GROUPS.map((g) => (
        <section
          key={g.key}
          className="ao-card"
          aria-label={g.title}
          style={{ gap: "var(--space-2)" }}
        >
          <div className="flex items-baseline gap-2">
            <h4 className="heading m-0">{g.title}</h4>
            {g.hint ? <span className="small text-ink-faint">{g.hint}</span> : null}
          </div>
          {data[g.key].length === 0 && !draft ? (
            <span className="small text-ink-faint">Nothing</span>
          ) : null}
          <ul className="m-0 flex list-none flex-col gap-2 p-0">
            {data[g.key].map((entry, i) => (
              <li key={i} className="flex items-start gap-2">
                {draft ? (
                  <input
                    className="ao-field flex-1"
                    aria-label={`${g.title} ${i + 1}`}
                    value={entry.text}
                    onChange={(e) =>
                      update(
                        g.key,
                        data[g.key].map((x, j) =>
                          j === i ? { text: e.target.value, source: "user" } : x,
                        ),
                      )
                    }
                  />
                ) : (
                  <span className="flex-1">{entry.text}</span>
                )}
                <SourceChip entry={entry} />
                {draft && entry.source === "agent" ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() =>
                      update(
                        g.key,
                        data[g.key].map((x, j) => (j === i ? { ...x, source: "user" } : x)),
                      )
                    }
                  >
                    Confirm
                  </Button>
                ) : null}
                {draft ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={`Remove ${g.title} ${i + 1}`}
                    onClick={() =>
                      update(
                        g.key,
                        data[g.key].filter((_, j) => j !== i),
                      )
                    }
                  >
                    Remove
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
          {draft ? (
            <div>
              <Button
                size="sm"
                variant="ghost"
                onClick={() => update(g.key, [...data[g.key], { text: "", source: "user" }])}
              >
                Add
              </Button>
            </div>
          ) : null}
        </section>
      ))}
    </div>
  );
}
