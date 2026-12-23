import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { ApprovalSummary } from "../../components/aaop/ApprovalCard";
import { Button } from "../../components/aaop/Controls";
import { QueryState } from "../../components/aaop/EmptyState";
import {
  addApprovalRule,
  deleteApprovalRule,
  describeError,
  getApprovalAuto,
  listApprovalRules,
  setApprovalAuto,
  testApprovalRule,
  type AutoMode,
  type RuleKind,
} from "../../lib/api";

const MODES: { value: AutoMode; label: string; help: string }[] = [
  { value: "off", label: "Off", help: "Every request waits for you." },
  {
    value: "rules",
    label: "My allow rules only",
    help: "Allowed when every part of the command matches one of your allow rules.",
  },
  {
    value: "low",
    label: "Low risk",
    help: "Your allow rules, plus commands AAOP knows as safe when nothing in them is risky: reading, building, testing, and editing files inside the project.",
  },
];

const KIND_LABEL: Record<RuleKind, string> = { ask: "Always ask", allow: "Allow" };

/**
 * Approval rules for every project (`projectId` null) or one project, with the project's
 * automatic approval and a place to try a command (ADR-025).
 */
export function ApprovalRulesCard({ projectId }: { projectId: string | null }) {
  const client = useQueryClient();
  const rulesKey = ["approval-rules", projectId] as const;
  const rules = useQuery({ queryKey: rulesKey, queryFn: () => listApprovalRules(projectId) });
  const ruleList = Array.isArray(rules.data) ? rules.data : [];
  const mode = useQuery({
    queryKey: ["approval-auto", projectId],
    queryFn: () => getApprovalAuto(projectId ?? ""),
    enabled: projectId !== null,
  });
  const invalidate = () => {
    void client.invalidateQueries({ queryKey: ["approval-rules"] });
    void client.invalidateQueries({ queryKey: ["approval-auto"] });
    void client.invalidateQueries({ queryKey: ["approvals"] });
  };
  const [kind, setKind] = useState<RuleKind>("ask");
  const [pattern, setPattern] = useState("");
  const [note, setNote] = useState("");
  const add = useMutation({
    mutationFn: () => addApprovalRule(projectId, kind, pattern, note.trim() || null),
    meta: { success: "Rule added" },
    onSuccess: () => {
      setPattern("");
      setNote("");
    },
    onSettled: invalidate,
  });
  const remove = useMutation({
    mutationFn: (id: string) => deleteApprovalRule(id),
    meta: { success: "Rule removed" },
    onSettled: invalidate,
  });
  const setMode = useMutation({
    mutationFn: (m: AutoMode) => setApprovalAuto(projectId ?? "", m),
    meta: { success: "Automatic approval updated" },
    onSettled: invalidate,
  });
  const [tryText, setTryText] = useState("");
  const trial = useMutation({ mutationFn: () => testApprovalRule(projectId, tryText) });
  const scope = projectId ? "this project" : "every project";
  return (
    <section className="ao-card" aria-label="Approval rules" style={{ gap: "var(--space-3)" }}>
      <div className="flex flex-col gap-1">
        <h2 className="heading m-0">Approval rules</h2>
        <p className="small m-0 text-ink-muted">
          Rules for {scope}. <b>Always ask</b> marks matching commands high risk; they always wait
          for you. <b>Allow</b> lets matching commands through when automatic approval is on.
          {projectId ? " Rules for every project (in Settings) apply here too." : ""}
        </p>
      </div>

      {projectId ? (
        <fieldset className="m-0 flex flex-col gap-1 border-0 p-0">
          <legend className="label mb-1 text-ink-muted">Automatic approval</legend>
          {MODES.map((m) => (
            <label key={m.value} className="flex items-start gap-2">
              <input
                type="radio"
                className="mt-1"
                name={`approval-auto-${projectId}`}
                checked={mode.data === m.value}
                disabled={setMode.isPending || mode.isPending}
                onChange={() => setMode.mutate(m.value)}
              />
              <span className="flex flex-col">
                <span className="body">{m.label}</span>
                <span className="small text-ink-faint">{m.help}</span>
              </span>
            </label>
          ))}
          <p className="small m-0 text-ink-faint">
            High risk is never allowed automatically, and neither is a command AAOP cannot fully
            read ($(…), backticks, eval, inline scripts, a pipe into a shell). This is a
            convenience, not a sandbox.
          </p>
        </fieldset>
      ) : null}

      <div className="flex flex-col gap-1">
        <span className="label text-ink-muted">Rules</span>
        <QueryState query={rules} what="rules" />
        {rules.data && ruleList.length === 0 ? (
          <p className="small m-0 text-ink-faint">No rules yet.</p>
        ) : null}
        <ul className="m-0 flex flex-col gap-1 p-0" style={{ listStyle: "none" }}>
          {ruleList.map((r) => (
            <li key={r.id} className="flex items-center gap-2">
              <span className={r.kind === "ask" ? "ao-chip ao-chip-danger" : "ao-chip"}>
                {KIND_LABEL[r.kind]}
              </span>
              <code className="mono-small break-all">{r.pattern}</code>
              {r.note ? <span className="small text-ink-faint">{r.note}</span> : null}
              <span className="flex-1" />
              <Button
                size="sm"
                variant="ghost"
                aria-label={`Remove rule ${r.pattern}`}
                disabled={remove.isPending}
                onClick={() => remove.mutate(r.id)}
              >
                Remove
              </Button>
            </li>
          ))}
        </ul>
      </div>

      <form
        className="flex flex-wrap items-end gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (pattern.trim()) add.mutate();
        }}
      >
        <label className="flex flex-col gap-1">
          <span className="label text-ink-muted">Kind</span>
          <select
            className="ao-field"
            style={{ width: 130 }}
            value={kind}
            onChange={(e) => setKind(e.target.value as RuleKind)}
          >
            <option value="ask">Always ask</option>
            <option value="allow">Allow</option>
          </select>
        </label>
        <label className="flex min-w-[200px] flex-1 flex-col gap-1">
          <span className="label text-ink-muted">Pattern</span>
          <input
            className="ao-field mono-small"
            placeholder="git push*  ·  npm run *  ·  Write(src/**)"
            value={pattern}
            onChange={(e) => setPattern(e.target.value)}
          />
        </label>
        <label className="flex min-w-[140px] flex-col gap-1">
          <span className="label text-ink-muted">Note (optional)</span>
          <input className="ao-field" value={note} onChange={(e) => setNote(e.target.value)} />
        </label>
        <Button type="submit" disabled={!pattern.trim() || add.isPending}>
          Add rule
        </Button>
      </form>
      <p className="small m-0 text-ink-faint">
        Patterns match each part of a command on its own: <code>npm run *</code> (starts with),{" "}
        <code>*production*</code> (anywhere), <code>git push</code> (the command, with any
        arguments), or a tool: <code>Write</code>, <code>Edit(src/**)</code>.
      </p>
      {add.error || remove.error || setMode.error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(add.error ?? remove.error ?? setMode.error)}
        </p>
      ) : null}

      <form
        className="flex flex-col gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (tryText.trim()) trial.mutate();
        }}
      >
        <label className="flex flex-col gap-1">
          <span className="label text-ink-muted">Try a command</span>
          <textarea
            className="ao-field mono-small"
            rows={2}
            placeholder="npm run typecheck && git push origin main"
            value={tryText}
            onChange={(e) => setTryText(e.target.value)}
          />
        </label>
        <div>
          <Button type="submit" size="sm" disabled={!tryText.trim() || trial.isPending}>
            Check
          </Button>
        </div>
      </form>
      {trial.data ? (
        <div className="flex flex-col gap-2" aria-label="Result">
          <p className="body m-0">
            {trial.data.autoAllow ? (
              <span className="text-success">Allowed automatically: {trial.data.autoAllow}.</span>
            ) : (
              <span>Waits for you: {trial.data.whyNot}.</span>
            )}
          </p>
          <ApprovalSummary
            approval={{
              analysis: trial.data.analysis,
            }}
          />
        </div>
      ) : null}
      {trial.error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(trial.error)}
        </p>
      ) : null}
    </section>
  );
}
