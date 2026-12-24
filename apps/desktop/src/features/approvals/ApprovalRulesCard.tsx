import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { ApprovalSummary } from "../../components/aaop/ApprovalCard";
import { Button, Segmented } from "../../components/aaop/Controls";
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
    label: "My allow rules",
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
  const uid = useId();
  const [openNote, setOpenNote] = useState<string | null>(null);
  const current = MODES.find((m) => m.value === mode.data);
  return (
    <section className="ao-card" aria-label="Approval rules">
      <div className="flex flex-col gap-1">
        <h2 className="heading m-0">Approval rules</h2>
        <p className="ao-prose small m-0 text-ink-muted">
          Rules for {scope}. <b>Always ask</b> marks matching commands high risk; they always wait
          for you. <b>Allow</b> lets matching commands through when automatic approval is on.
          {projectId ? " Rules for every project (in Settings) apply here too." : ""}
        </p>
      </div>

      {projectId ? (
        <div className="flex flex-col gap-1">
          <span className="label text-ink-muted">Automatic approval</span>
          <Segmented
            label="Automatic approval"
            value={mode.data ?? "off"}
            options={MODES}
            onChange={(m) => {
              if (m !== mode.data && !setMode.isPending) setMode.mutate(m);
            }}
          />
          {current ? <p className="ao-prose small m-0 text-ink-muted">{current.help}</p> : null}
          <p className="ao-prose small m-0 text-ink-faint">
            High risk, and commands AAOP cannot fully read ($(…), backticks, eval, inline scripts, a
            pipe into a shell), are never allowed automatically. This is a convenience, not a
            sandbox.
          </p>
        </div>
      ) : null}

      <div className="flex flex-col gap-1">
        <span className="label text-ink-muted">Rules</span>
        <QueryState query={rules} what="rules" />
        {rules.data && ruleList.length === 0 ? (
          <p className="small m-0 text-ink-faint">No rules yet.</p>
        ) : null}
        {ruleList.length > 0 ? (
          <ul className="ao-rule-list" aria-label="Rules">
            {ruleList.map((r) => {
              const open = openNote === r.id;
              return (
                <li key={r.id} className="ao-rule-row">
                  <span className="ao-rule-kind">
                    <span className={r.kind === "ask" ? "ao-chip ao-chip-danger" : "ao-chip"}>
                      {KIND_LABEL[r.kind]}
                    </span>
                  </span>
                  <code className="ao-rule-pattern" title={r.pattern}>
                    {r.pattern}
                  </code>
                  {r.note ? (
                    <span
                      role="button"
                      tabIndex={0}
                      className="ao-rule-note"
                      data-open={open}
                      aria-expanded={open}
                      title={open ? "Show less" : "Show the whole note"}
                      onClick={() => setOpenNote(open ? null : r.id)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          setOpenNote(open ? null : r.id);
                        }
                      }}
                    >
                      {r.note}
                    </span>
                  ) : (
                    <span className="ao-rule-spacer" />
                  )}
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
              );
            })}
          </ul>
        ) : null}
      </div>

      <form
        className="ao-rule-form"
        aria-label="Add a rule"
        onSubmit={(e) => {
          e.preventDefault();
          if (pattern.trim()) add.mutate();
        }}
      >
        <label htmlFor={`${uid}-kind`} className="label text-ink-muted">
          Kind
        </label>
        <label htmlFor={`${uid}-pattern`} className="label text-ink-muted">
          Pattern
        </label>
        <label htmlFor={`${uid}-note`} className="label text-ink-muted">
          Note (optional)
        </label>
        <span />
        <select
          id={`${uid}-kind`}
          className="ao-field"
          value={kind}
          onChange={(e) => setKind(e.target.value as RuleKind)}
        >
          <option value="ask">Always ask</option>
          <option value="allow">Allow</option>
        </select>
        <input
          id={`${uid}-pattern`}
          className="ao-field mono-small"
          placeholder="e.g. git push*"
          value={pattern}
          onChange={(e) => setPattern(e.target.value)}
        />
        <input
          id={`${uid}-note`}
          className="ao-field"
          value={note}
          onChange={(e) => setNote(e.target.value)}
        />
        <Button type="submit" variant="primary" disabled={!pattern.trim() || add.isPending}>
          Add rule
        </Button>
      </form>
      <p className="ao-prose small m-0 text-ink-faint">
        Each part of a command is matched on its own:{" "}
        <code className="ao-inline-code">npm run *</code> starts with,{" "}
        <code className="ao-inline-code">*production*</code> anywhere,{" "}
        <code className="ao-inline-code">git push</code> the command with any arguments, or a tool:{" "}
        <code className="ao-inline-code">Write</code>,{" "}
        <code className="ao-inline-code">Edit(src/**)</code>.
      </p>
      {add.error || remove.error || setMode.error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(add.error ?? remove.error ?? setMode.error)}
        </p>
      ) : null}

      <form
        className="flex flex-col gap-1"
        onSubmit={(e) => {
          e.preventDefault();
          if (tryText.trim()) trial.mutate();
        }}
      >
        <label htmlFor={`${uid}-try`} className="label text-ink-muted">
          Try a command
        </label>
        <div className="ao-rule-try">
          <textarea
            id={`${uid}-try`}
            className="ao-field mono-small"
            rows={2}
            placeholder="npm run typecheck && git push origin main"
            value={tryText}
            onChange={(e) => setTryText(e.target.value)}
          />
          <Button type="submit" disabled={!tryText.trim() || trial.isPending}>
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
