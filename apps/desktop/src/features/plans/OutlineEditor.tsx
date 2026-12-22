import { useState } from "react";
import { Button } from "../../components/aaop/Controls";
import type { StepOutline } from "../../lib/api";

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
      style={{ resize: "vertical" }}
      rows={Math.min(16, Math.max(3, text.split("\n").length + Math.floor(text.length / 90)))}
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

/** A textarea that grows with its content (up to a limit), so long text is read without scrolling. */
function GrowingText({
  label,
  value,
  onChange,
  min = 3,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  min?: number;
}) {
  const rows = Math.min(
    24,
    Math.max(min, value.split("\n").length + Math.floor(value.length / 90)),
  );
  return (
    <textarea
      aria-label={label}
      className="ao-field"
      style={{ resize: "vertical" }}
      rows={rows}
      value={value}
      onChange={(e) => onChange(e.target.value)}
    />
  );
}

/** The form for one step (opened by its card's Edit). */
export function StepEditor({
  initial,
  onSave,
  onCancel,
}: {
  initial: StepOutline;
  onSave: (step: StepOutline) => void;
  onCancel: () => void;
}) {
  const [step, setStep] = useState(initial);
  const set = (patch: Partial<StepOutline>) => setStep((s) => ({ ...s, ...patch }));
  return (
    <article
      className="flex flex-col gap-3 rounded-lg border-2 border-line-strong bg-bg-000 p-4"
      aria-label={`Editing ${initial.key || "new step"}`}
    >
      <div className="grid grid-cols-[140px_minmax(0,1fr)] gap-2">
        <label className="flex flex-col gap-1">
          <span className="label text-ink-muted">Key</span>
          <input
            aria-label="Key"
            className="ao-field mono min-w-0"
            value={step.key}
            onChange={(e) => set({ key: e.target.value })}
          />
        </label>
        <label className="flex flex-col gap-1">
          <span className="label text-ink-muted">Title</span>
          <input
            aria-label="Title"
            className="ao-field min-w-0"
            value={step.title}
            onChange={(e) => set({ title: e.target.value })}
          />
        </label>
      </div>
      <label className="flex flex-col gap-1">
        <span className="label text-ink-muted">Objective · what the agent builds in this step</span>
        <GrowingText
          label="Objective"
          value={step.objective}
          min={5}
          onChange={(objective) => set({ objective })}
        />
      </label>
      <label className="flex flex-col gap-1">
        <span className="label text-ink-muted">Acceptance criteria · one per line</span>
        <ListField
          multiline
          value={step.acceptanceCriteria}
          onChange={(acceptanceCriteria) => set({ acceptanceCriteria })}
        />
      </label>
      <div className="grid grid-cols-2 gap-2">
        <label className="flex flex-col gap-1">
          <span className="label text-ink-muted">Depends on · keys, comma-separated</span>
          <ListField
            className="ao-field mono"
            value={step.dependsOn}
            onChange={(dependsOn) => set({ dependsOn })}
          />
        </label>
        <label className="flex flex-col gap-1">
          <span className="label text-ink-muted">Read first · documents or sections</span>
          <ListField value={step.sections} onChange={(sections) => set({ sections })} />
        </label>
      </div>
      <label className="flex flex-col gap-1">
        <span className="label text-ink-muted">Constraints · one per line</span>
        <ListField
          multiline
          value={step.constraints}
          onChange={(constraints) => set({ constraints })}
        />
      </label>
      <div className="flex justify-end gap-2">
        <Button variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
        <Button variant="primary" onClick={() => onSave(step)}>
          Save step
        </Button>
      </div>
    </article>
  );
}
