import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import type { PlanOutline, StepOutline } from "../../lib/api";
import { CHECK_HELP, CHECK_LABEL, StepEditor } from "./OutlineEditor";

/** A new, unused key for a step in milestone `m` (0-based). */
export function nextKey(outline: PlanOutline, m: number, taken: string[] = []): string {
  const used = new Set([...taken, ...outline.milestones.flatMap((x) => x.steps.map((s) => s.key))]);
  for (let n = 1; ; n++) {
    const key = `m${m + 1}-${n}`;
    if (!used.has(key)) return key;
  }
}

function Chip({ children, title }: { children: string; title?: string }) {
  return (
    <span className="ao-chip max-w-[260px] truncate" title={title ?? children}>
      {children}
    </span>
  );
}

function StepCard({
  step,
  index,
  open,
  editing,
  canMoveUp,
  canMoveDown,
  readOnly,
  onToggle,
  onEdit,
  onSave,
  onCancel,
  onMove,
  onRemove,
}: {
  step: StepOutline;
  index: number;
  open: boolean;
  editing: boolean;
  canMoveUp: boolean;
  canMoveDown: boolean;
  readOnly: boolean;
  onToggle: () => void;
  onEdit: () => void;
  onSave: (step: StepOutline) => void;
  onCancel: () => void;
  onMove: (by: -1 | 1) => void;
  onRemove: () => void;
}) {
  if (editing) {
    return <StepEditor initial={step} onSave={onSave} onCancel={onCancel} />;
  }
  return (
    <article
      className="flex flex-col gap-2 rounded-lg border border-line bg-bg-000 p-4"
      aria-label={`Step ${step.key}`}
    >
      <header className="flex flex-wrap items-start gap-2">
        <button
          type="button"
          className="flex min-w-[200px] flex-1 items-start gap-2 text-left"
          aria-expanded={open}
          onClick={onToggle}
        >
          <span className="small mt-0.5 flex-none text-ink-faint">
            {open ? "▾" : "▸"} {index}.
          </span>
          <span className="flex min-w-0 flex-col gap-1">
            <span className="body font-medium text-ink">{step.title || "Untitled step"}</span>
            <span className="flex flex-wrap items-center gap-1">
              <span className="mono small text-ink-faint">{step.key}</span>
              {step.dependsOn.map((d) => (
                <Chip key={d}>{`after ${d}`}</Chip>
              ))}
            </span>
          </span>
        </button>
        {readOnly ? null : (
          <div className="flex flex-none items-center gap-1">
            <Button size="sm" variant="ghost" onClick={onEdit}>
              Edit
            </Button>
            <Button
              size="sm"
              variant="ghost"
              aria-label="Move up"
              disabled={!canMoveUp}
              onClick={() => onMove(-1)}
            >
              ↑
            </Button>
            <Button
              size="sm"
              variant="ghost"
              aria-label="Move down"
              disabled={!canMoveDown}
              onClick={() => onMove(1)}
            >
              ↓
            </Button>
            <Button size="sm" variant="ghost" onClick={onRemove}>
              Remove
            </Button>
          </div>
        )}
      </header>
      <p
        className={
          open
            ? "body m-0 whitespace-pre-wrap text-ink-muted"
            : "body m-0 line-clamp-2 text-ink-muted"
        }
      >
        {step.objective || "No objective yet."}
      </p>
      {open ? (
        <div className="flex flex-col gap-3">
          {step.acceptanceCriteria.length ? (
            <div className="flex flex-col gap-1">
              <span className="label text-ink-faint">Acceptance criteria</span>
              <ul className="body m-0 flex flex-col gap-1 pl-5">
                {step.acceptanceCriteria.map((c, i) => (
                  <li key={i}>
                    <span className={`ao-check ao-check-${c.check}`} title={CHECK_HELP[c.check]}>
                      {CHECK_LABEL[c.check]}
                    </span>{" "}
                    {c.text}
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
          {step.sections.length ? (
            <div className="flex flex-wrap items-center gap-1">
              <span className="label mr-1 text-ink-faint">Read first</span>
              {step.sections.map((s) => (
                <Chip key={s}>{s}</Chip>
              ))}
            </div>
          ) : null}
          {step.constraints.length ? (
            <div className="flex flex-col gap-1">
              <span className="label text-ink-faint">Constraints</span>
              <ul className="body m-0 flex flex-col gap-1 pl-5">
                {step.constraints.map((c, i) => (
                  <li key={i}>{c}</li>
                ))}
              </ul>
            </div>
          ) : null}
        </div>
      ) : null}
    </article>
  );
}

/**
 * The draft as a document: milestones as sections, steps as cards that open for the full
 * objective and criteria. Each step is edited on its own; `onChange` gets the whole outline.
 */
/** What the user should try when reviewing a milestone; edited as one item per line. */
function MilestoneChecklist({
  items,
  readOnly,
  onChange,
}: {
  items: string[];
  readOnly: boolean;
  onChange: (items: string[]) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  if (editing) {
    return (
      <div className="flex flex-col gap-1">
        <span className="label text-ink-muted">You try at the review · one per line</span>
        <textarea
          aria-label="Milestone checklist"
          className="ao-field"
          rows={Math.max(3, text.split("\n").length)}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <div className="flex gap-2">
          <Button
            size="sm"
            onClick={() => {
              onChange(
                text
                  .split("\n")
                  .map((l) => l.trim())
                  .filter(Boolean),
              );
              setEditing(false);
            }}
          >
            Save
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setEditing(false)}>
            Cancel
          </Button>
        </div>
      </div>
    );
  }
  if (items.length === 0 && readOnly) return null;
  return (
    <div className="ao-checklist-preview">
      <span className="label text-ink-faint">You try at the review</span>
      {items.length ? (
        <ul className="small m-0 flex flex-col gap-0.5 pl-5">
          {items.map((item, i) => (
            <li key={i}>{item}</li>
          ))}
        </ul>
      ) : (
        <span className="small text-ink-faint">Nothing listed yet.</span>
      )}
      {readOnly ? null : (
        <div>
          <Button
            size="sm"
            variant="ghost"
            onClick={() => {
              setText(items.join("\n"));
              setEditing(true);
            }}
          >
            Edit checklist
          </Button>
        </div>
      )}
    </div>
  );
}

export function PlanOutlineView({
  outline,
  readOnly = false,
  onChange,
  after,
}: {
  outline: PlanOutline;
  readOnly?: boolean;
  /** Milestones before these ones (a reopened plan's finished part): numbering continues. */
  after?: PlanOutline | undefined;
  onChange: (outline: PlanOutline) => void;
}) {
  const [open, setOpen] = useState<Set<string>>(new Set());
  const firstMilestone = after?.milestones.length ?? 0;
  const firstStep = after?.milestones.reduce((n, x) => n + x.steps.length, 0) ?? 0;
  const takenKeys = after?.milestones.flatMap((x) => x.steps.map((st) => st.key)) ?? [];
  const [editing, setEditing] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<number | null>(null);
  const [name, setName] = useState("");
  const all = outline.milestones.flatMap((m) => m.steps.map((s) => s.key));
  const allOpen = all.length > 0 && all.every((k) => open.has(k));
  const setSteps = (m: number, steps: StepOutline[]) =>
    onChange({ milestones: outline.milestones.map((x, i) => (i === m ? { ...x, steps } : x)) });
  const toggle = (key: string) =>
    setOpen((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  // Steps are numbered across milestones: where each milestone's numbering starts.
  const starts = outline.milestones.map((_, m) =>
    outline.milestones.slice(0, m).reduce((n, x) => n + x.steps.length, 0),
  );
  return (
    <div className="flex flex-col gap-6">
      <div className="flex items-center gap-2">
        <span className="small text-ink-muted">
          {outline.milestones.length} milestone{outline.milestones.length === 1 ? "" : "s"} ·{" "}
          {all.length} step
          {all.length === 1 ? "" : "s"}
        </span>
        <div className="flex-1" />
        <Button
          size="sm"
          variant="ghost"
          onClick={() => setOpen(allOpen ? new Set() : new Set(all))}
        >
          {allOpen ? "Collapse all" : "Expand all"}
        </Button>
      </div>
      {outline.milestones.map((milestone, m) => (
        <section
          key={m}
          aria-label={milestone.name || `Milestone ${firstMilestone + m + 1}`}
          className="flex flex-col gap-3"
        >
          <header className="flex items-center gap-2 border-b border-line pb-2">
            {renaming === m ? (
              <>
                <input
                  aria-label="Milestone name"
                  className="ao-field flex-1"
                  value={name}
                  autoFocus
                  onChange={(e) => setName(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      onChange({
                        milestones: outline.milestones.map((x, i) =>
                          i === m ? { ...x, name: name.trim() || x.name } : x,
                        ),
                      });
                      setRenaming(null);
                    }
                    if (e.key === "Escape") setRenaming(null);
                  }}
                />
                <Button
                  size="sm"
                  onClick={() => {
                    onChange({
                      milestones: outline.milestones.map((x, i) =>
                        i === m ? { ...x, name: name.trim() || x.name } : x,
                      ),
                    });
                    setRenaming(null);
                  }}
                >
                  Save
                </Button>
              </>
            ) : (
              <>
                <h3 className="heading m-0 flex-1">
                  <span className="text-ink-faint">Milestone {firstMilestone + m + 1} · </span>
                  {milestone.name || "Untitled"}
                </h3>
                <span className="small text-ink-faint">
                  {milestone.steps.length} step{milestone.steps.length === 1 ? "" : "s"}
                </span>
                {readOnly ? null : (
                  <>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => {
                        setName(milestone.name);
                        setRenaming(m);
                      }}
                    >
                      Rename
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() =>
                        onChange({ milestones: outline.milestones.filter((_, i) => i !== m) })
                      }
                    >
                      Remove
                    </Button>
                  </>
                )}
              </>
            )}
          </header>
          <MilestoneChecklist
            items={milestone.checklist ?? []}
            readOnly={readOnly}
            onChange={(checklist) =>
              onChange({
                milestones: outline.milestones.map((x, i) => (i === m ? { ...x, checklist } : x)),
              })
            }
          />
          {milestone.steps.map((step, s) => {
            return (
              <StepCard
                key={step.key || s}
                step={step}
                index={firstStep + (starts[m] ?? 0) + s + 1}
                open={open.has(step.key)}
                editing={editing === `${m}:${s}`}
                canMoveUp={s > 0}
                canMoveDown={s < milestone.steps.length - 1}
                readOnly={readOnly}
                onToggle={() => toggle(step.key)}
                onEdit={() => setEditing(`${m}:${s}`)}
                onCancel={() => setEditing(null)}
                onSave={(next) => {
                  setSteps(
                    m,
                    milestone.steps.map((x, i) => (i === s ? next : x)),
                  );
                  setEditing(null);
                }}
                onMove={(by) => {
                  const steps = [...milestone.steps];
                  const to = s + by;
                  [steps[s], steps[to]] = [steps[to] as StepOutline, steps[s] as StepOutline];
                  setSteps(m, steps);
                }}
                onRemove={() =>
                  setSteps(
                    m,
                    milestone.steps.filter((_, i) => i !== s),
                  )
                }
              />
            );
          })}
          {readOnly ? null : (
            <div>
              <Button
                size="sm"
                onClick={() => {
                  const key = nextKey(outline, firstMilestone + m, takenKeys);
                  setSteps(m, [
                    ...milestone.steps,
                    {
                      key,
                      title: "",
                      objective: "",
                      sections: [],
                      constraints: [],
                      acceptanceCriteria: [],
                      dependsOn: [],
                    },
                  ]);
                  setEditing(`${m}:${milestone.steps.length}`);
                }}
              >
                Add step
              </Button>
            </div>
          )}
        </section>
      ))}
      {readOnly ? null : (
        <div>
          <Button
            onClick={() =>
              onChange({
                milestones: [
                  ...outline.milestones,
                  { name: `Milestone ${outline.milestones.length + 1}`, steps: [] },
                ],
              })
            }
          >
            Add milestone
          </Button>
        </div>
      )}
    </div>
  );
}
