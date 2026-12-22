import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import type { PlanOutline, StepOutline } from "../../lib/api";

const words = (text: string) =>
  text
    .split(",")
    .map((w) => w.trim())
    .filter(Boolean);
const lines = (text: string) =>
  text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

/** A list typed as text: keeps what the user types (separators included) and reports the list. */
function ListField({
  value,
  multiline,
  className,
  onChange,
}: {
  value: string[];
  multiline?: boolean;
  className?: string;
  onChange: (list: string[]) => void;
}) {
  const parse = multiline ? lines : words;
  const join = (list: string[]) => list.join(multiline ? "\n" : ", ");
  const [text, setText] = useState(join(value));
  // Follow outside changes (a new proposal), not our own edits: adjusted while rendering.
  const [seen, setSeen] = useState(value);
  if (seen !== value) {
    setSeen(value);
    if (JSON.stringify(parse(text)) !== JSON.stringify(value)) setText(join(value));
  }
  const update = (next: string) => {
    setText(next);
    onChange(parse(next));
  };
  return multiline ? (
    <textarea
      className={className ?? "ao-field"}
      style={{ minHeight: 48, resize: "vertical" }}
      value={text}
      onChange={(e) => update(e.target.value)}
    />
  ) : (
    <input
      className={className ?? "ao-field"}
      value={text}
      onChange={(e) => update(e.target.value)}
    />
  );
}

function nextKey(outline: PlanOutline, milestone: number): string {
  const used = new Set(outline.milestones.flatMap((m) => m.steps.map((s) => s.key)));
  for (let n = 1; ; n++) {
    const key = `m${milestone + 1}-${n}`;
    if (!used.has(key)) return key;
  }
}

/** The plan's milestones and steps as a list (no graph editor, ADR-022). */
export function OutlineEditor({
  outline,
  onChange,
}: {
  outline: PlanOutline;
  onChange: (outline: PlanOutline) => void;
}) {
  const setMilestone = (m: number, patch: Partial<PlanOutline["milestones"][number]>) =>
    onChange({
      milestones: outline.milestones.map((x, i) => (i === m ? { ...x, ...patch } : x)),
    });
  const setStep = (m: number, s: number, patch: Partial<StepOutline>) =>
    setMilestone(m, {
      steps: (outline.milestones[m]?.steps ?? []).map((x, i) => (i === s ? { ...x, ...patch } : x)),
    });
  const addStep = (m: number) =>
    setMilestone(m, {
      steps: [
        ...(outline.milestones[m]?.steps ?? []),
        {
          key: nextKey(outline, m),
          title: "",
          objective: "",
          sections: [],
          constraints: [],
          acceptanceCriteria: [],
          dependsOn: [],
        },
      ],
    });
  const removeStep = (m: number, s: number) =>
    setMilestone(m, { steps: (outline.milestones[m]?.steps ?? []).filter((_, i) => i !== s) });
  const moveStep = (m: number, s: number, by: -1 | 1) => {
    const steps = [...(outline.milestones[m]?.steps ?? [])];
    const to = s + by;
    if (to < 0 || to >= steps.length) return;
    [steps[s], steps[to]] = [steps[to] as StepOutline, steps[s] as StepOutline];
    setMilestone(m, { steps });
  };

  return (
    <div className="flex flex-col gap-4">
      {outline.milestones.map((milestone, m) => (
        <section
          key={m}
          className="ao-card"
          aria-label={`Milestone ${m + 1}`}
          style={{ gap: "var(--space-3)" }}
        >
          <div className="flex items-center gap-2">
            <span className="label text-ink-faint">Milestone {m + 1}</span>
            <input
              aria-label={`Milestone ${m + 1} name`}
              className="ao-field flex-1"
              value={milestone.name}
              onChange={(e) => setMilestone(m, { name: e.target.value })}
            />
            <Button
              variant="ghost"
              size="sm"
              onClick={() => onChange({ milestones: outline.milestones.filter((_, i) => i !== m) })}
            >
              Remove
            </Button>
          </div>
          {milestone.steps.map((step, s) => (
            <div
              key={s}
              className="flex flex-col gap-2 rounded-md border border-line p-3"
              aria-label={`Step ${step.key || s + 1}`}
              role="group"
            >
              <div className="grid grid-cols-[120px_minmax(0,1fr)_auto_auto_auto] items-center gap-2">
                <input
                  aria-label="Key"
                  className="ao-field mono min-w-0"
                  value={step.key}
                  onChange={(e) => setStep(m, s, { key: e.target.value })}
                />
                <input
                  aria-label="Title"
                  className="ao-field min-w-0"
                  placeholder="Title"
                  value={step.title}
                  onChange={(e) => setStep(m, s, { title: e.target.value })}
                />
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label="Move up"
                  onClick={() => moveStep(m, s, -1)}
                >
                  ↑
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label="Move down"
                  onClick={() => moveStep(m, s, 1)}
                >
                  ↓
                </Button>
                <Button variant="ghost" size="sm" onClick={() => removeStep(m, s)}>
                  Remove
                </Button>
              </div>
              <textarea
                aria-label="Objective"
                className="ao-field"
                style={{ minHeight: 56, resize: "vertical" }}
                placeholder="What the agent should build in this step"
                value={step.objective}
                onChange={(e) => setStep(m, s, { objective: e.target.value })}
              />
              <div className="grid grid-cols-2 gap-2">
                <label className="flex flex-col gap-1">
                  <span className="label text-ink-muted">Depends on · keys, comma-separated</span>
                  <ListField
                    className="ao-field mono"
                    value={step.dependsOn}
                    onChange={(dependsOn) => setStep(m, s, { dependsOn })}
                  />
                </label>
                <label className="flex flex-col gap-1">
                  <span className="label text-ink-muted">Sections to read · comma-separated</span>
                  <ListField
                    value={step.sections}
                    onChange={(sections) => setStep(m, s, { sections })}
                  />
                </label>
              </div>
              <label className="flex flex-col gap-1">
                <span className="label text-ink-muted">Acceptance criteria · one per line</span>
                <ListField
                  multiline
                  value={step.acceptanceCriteria}
                  onChange={(acceptanceCriteria) => setStep(m, s, { acceptanceCriteria })}
                />
              </label>
            </div>
          ))}
          <div>
            <Button size="sm" onClick={() => addStep(m)}>
              Add step
            </Button>
          </div>
        </section>
      ))}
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
    </div>
  );
}
